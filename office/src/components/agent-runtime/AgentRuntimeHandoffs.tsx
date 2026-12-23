import { useEffect } from "react";
import type {
  AgentHandoffDetailDto,
  AgentHandoffSummaryDto,
} from "../../coreApi";
import { formatTimestamp, shortId } from "../../format";
import { useI18n } from "../../i18n";
import { StatusBadge } from "../office/StatusBadge";
import { Badge } from "../ui/Badge";
import { Button } from "../ui/Button";
import { Input } from "../ui/Field";
import { EmptyState, Panel } from "../ui/Surface";
import {
  CANCELLABLE_HANDOFF_STATES,
  prettyJson,
  TERMINAL_HANDOFF_STATES,
} from "./agentRuntimeFormat";

export interface HandoffBusy {
  handoffId: string;
  kind: "replay" | "cancel";
}

function HandoffDetail({ detail }: { detail: AgentHandoffDetailDto }) {
  const { t } = useI18n();
  const handoff = detail.handoff;
  return (
    <section
      className="agent-runtime-handoff-detail"
      aria-label={t("agentRuntime.handoffs.detailTitle", {
        id: shortId(handoff.handoffId),
      })}
    >
      <div className="section-heading">
        <h3>
          {t("agentRuntime.handoffs.detailTitle", {
            id: shortId(handoff.handoffId),
          })}
        </h3>
        <StatusBadge status={handoff.state} />
      </div>
      <dl className="agent-runtime-facts agent-runtime-facts--compact">
        <div>
          <dt>{t("agentRuntime.handoffs.id")}</dt>
          <dd>
            <code>{handoff.handoffId}</code>
          </dd>
        </div>
        <div>
          <dt>{t("agentRuntime.handoffs.correlation")}</dt>
          <dd>
            <code>{handoff.correlationId}</code>
          </dd>
        </div>
        <div>
          <dt>{t("agentRuntime.handoffs.idempotency")}</dt>
          <dd>
            <code>{handoff.idempotencyKey}</code>
          </dd>
        </div>
        <div>
          <dt>{t("agentRuntime.handoffs.parent")}</dt>
          <dd>
            {handoff.parentHandoffId ? (
              <code>{shortId(handoff.parentHandoffId)}</code>
            ) : (
              t("agentRuntime.value.none")
            )}
          </dd>
        </div>
        <div>
          <dt>{t("agentRuntime.handoffs.fromSession")}</dt>
          <dd>
            <code>{shortId(handoff.fromSessionId)}</code>
          </dd>
        </div>
        <div>
          <dt>{t("agentRuntime.handoffs.toSession")}</dt>
          <dd>
            {handoff.toSessionId ? (
              <code>{shortId(handoff.toSessionId)}</code>
            ) : (
              t("agentRuntime.value.notRecorded")
            )}
          </dd>
        </div>
        <div>
          <dt>{t("agentRuntime.handoffs.expectedSchema")}</dt>
          <dd>
            <code>{handoff.expectedSchema}</code>
          </dd>
        </div>
        <div>
          <dt>{t("agentRuntime.handoffs.reviewerMode")}</dt>
          <dd>
            {handoff.reviewerMode ?? t("agentRuntime.value.notRecorded")}
            {handoff.reviewerSpecialization
              ? ` · ${handoff.reviewerSpecialization}`
              : ""}
          </dd>
        </div>
        <div>
          <dt>{t("agentRuntime.handoffs.independence")}</dt>
          <dd>
            {handoff.independent === true
              ? t("agentRuntime.handoffs.independent")
              : handoff.independent === false
                ? t("agentRuntime.handoffs.notIndependent")
                : t("agentRuntime.value.notRecorded")}
          </dd>
        </div>
      </dl>
      {[
        [
          "inputs",
          t("agentRuntime.handoffs.inputs"),
          detail.inputsJson,
          detail.inputsTruncated,
        ],
        [
          "constraints",
          t("agentRuntime.handoffs.constraints"),
          detail.constraintsJson,
          detail.constraintsTruncated,
        ],
        [
          "evidence",
          t("agentRuntime.handoffs.evidenceRefs"),
          detail.evidenceRefsJson,
          detail.evidenceRefsTruncated,
        ],
        [
          "context",
          t("agentRuntime.handoffs.contextManifest"),
          detail.contextManifestJson,
          detail.contextManifestTruncated,
        ],
      ].map(([key, label, value, truncated]) => (
        <details className="agent-runtime-details" key={String(key)}>
          <summary>{label}</summary>
          {truncated && (
            <p className="warning agent-runtime-json-warning">
              {t("agentRuntime.handoffs.truncated")}
            </p>
          )}
          <pre className="agent-runtime-json">{prettyJson(String(value))}</pre>
        </details>
      ))}
      <h4>{t("agentRuntime.handoffs.receipts")}</h4>
      {detail.receipts.length === 0 ? (
        <p className="muted">{t("agentRuntime.handoffs.noReceipts")}</p>
      ) : (
        <div className="table-responsive">
          <table>
            <caption className="ui-visually-hidden">
              {t("agentRuntime.handoffs.receiptsCaption")}
            </caption>
            <thead>
              <tr>
                <th>{t("agentRuntime.handoffs.receiptSequence")}</th>
                <th>{t("agentRuntime.handoffs.receiptState")}</th>
                <th>{t("agentRuntime.handoffs.receiptReplayed")}</th>
                <th>{t("agentRuntime.handoffs.receiptActor")}</th>
                <th>{t("agentRuntime.handoffs.receiptDetail")}</th>
                <th>{t("agentRuntime.handoffs.receiptCreated")}</th>
              </tr>
            </thead>
            <tbody>
              {detail.receipts.map((receipt) => (
                <tr key={receipt.receiptId}>
                  <td data-label={t("agentRuntime.handoffs.receiptSequence")}>
                    #{receipt.sequence}
                  </td>
                  <td data-label={t("agentRuntime.handoffs.receiptState")}>
                    <StatusBadge status={receipt.state} />
                  </td>
                  <td data-label={t("agentRuntime.handoffs.receiptReplayed")}>
                    {receipt.replayed
                      ? t("agentRuntime.value.yes")
                      : t("agentRuntime.value.no")}
                  </td>
                  <td data-label={t("agentRuntime.handoffs.receiptActor")}>
                    {receipt.coreActor}
                  </td>
                  <td data-label={t("agentRuntime.handoffs.receiptDetail")}>
                    {receipt.detail}
                  </td>
                  <td
                    className="muted"
                    data-label={t("agentRuntime.handoffs.receiptCreated")}
                  >
                    {formatTimestamp(receipt.createdAt)}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </section>
  );
}

export function AgentRuntimeHandoffs({
  handoffs,
  sectionError,
  selectedId,
  detail,
  detailLoading,
  detailError,
  busy,
  error,
  notice,
  cancelTarget,
  cancelReason,
  onInspect,
  onReplay,
  onRequestCancel,
  onCancelReason,
  onConfirmCancel,
  onDismissCancel,
}: {
  handoffs: AgentHandoffSummaryDto[];
  sectionError: string | null;
  selectedId: string | null;
  detail: AgentHandoffDetailDto | null;
  detailLoading: boolean;
  detailError: string | null;
  busy: HandoffBusy | null;
  error: string | null;
  notice: string | null;
  cancelTarget: string | null;
  cancelReason: string;
  onInspect: (handoffId: string) => void;
  onReplay: (handoffId: string) => void;
  onRequestCancel: (handoffId: string) => void;
  onCancelReason: (value: string) => void;
  onConfirmCancel: () => void;
  onDismissCancel: () => void;
}) {
  const { t } = useI18n();

  useEffect(() => {
    if (!cancelTarget) return;
    document.getElementById("agent-runtime-cancel-reason")?.focus();
  }, [cancelTarget]);

  return (
    <Panel>
      <div className="section-heading">
        <h2>{t("agentRuntime.handoffs.title")}</h2>
        <span className="muted">
          {t("agentRuntime.handoffs.hint", { count: handoffs.length })}
        </span>
      </div>
      <p className="muted">{t("agentRuntime.handoffs.replayNote")}</p>
      {sectionError && (
        <p className="ui-callout ui-callout--danger" role="alert">
          {sectionError}
        </p>
      )}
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
      {cancelTarget && (
        <section
          className="ui-callout ui-callout--attention agent-runtime-confirm"
          aria-label={t("agentRuntime.handoffs.confirmCancelTitle")}
        >
          <h3>{t("agentRuntime.handoffs.confirmCancelTitle")}</h3>
          <p>
            {t("agentRuntime.handoffs.confirmCancelBody", {
              id: shortId(cancelTarget),
            })}
          </p>
          <Input
            id="agent-runtime-cancel-reason"
            label={t("agentRuntime.handoffs.cancelReason")}
            help={t("agentRuntime.handoffs.cancelReasonHelp")}
            value={cancelReason}
            maxLength={500}
            onChange={(event) => onCancelReason(event.target.value)}
          />
          <div className="row">
            <Button
              variant="danger"
              disabled={busy !== null || cancelReason.trim() === ""}
              onClick={onConfirmCancel}
            >
              {busy?.kind === "cancel"
                ? t("agentRuntime.handoffs.cancelling")
                : t("agentRuntime.handoffs.confirmCancel")}
            </Button>
            <Button disabled={busy !== null} onClick={onDismissCancel}>
              {t("agentRuntime.common.cancel")}
            </Button>
          </div>
        </section>
      )}
      {handoffs.length === 0 ? (
        <EmptyState
          title={t("agentRuntime.handoffs.emptyTitle")}
          description={t("agentRuntime.handoffs.emptyDescription")}
        />
      ) : (
        <>
          <div className="table-responsive">
            <table>
              <caption className="ui-visually-hidden">
                {t("agentRuntime.handoffs.caption")}
              </caption>
              <thead>
                <tr>
                  <th>{t("agentRuntime.handoffs.route")}</th>
                  <th>{t("agentRuntime.handoffs.task")}</th>
                  <th>{t("agentRuntime.handoffs.state")}</th>
                  <th>{t("agentRuntime.handoffs.constraints")}</th>
                  <th>{t("agentRuntime.handoffs.lease")}</th>
                  <th>{t("agentRuntime.handoffs.timing")}</th>
                  <th>{t("agentRuntime.handoffs.actions")}</th>
                </tr>
              </thead>
              <tbody>
                {handoffs.map((handoff) => {
                  const terminal = TERMINAL_HANDOFF_STATES.has(
                    handoff.state.toUpperCase(),
                  );
                  const cancellable = CANCELLABLE_HANDOFF_STATES.has(
                    handoff.state.toUpperCase(),
                  );
                  const rowBusy =
                    busy?.handoffId === handoff.handoffId ? busy.kind : null;
                  return (
                    <tr key={handoff.handoffId}>
                      <td data-label={t("agentRuntime.handoffs.route")}>
                        <strong>
                          {handoff.fromRole} → {handoff.toRole}
                        </strong>
                        <span className="agent-runtime-note">
                          <code>{shortId(handoff.handoffId)}</code>
                        </span>
                      </td>
                      <td data-label={t("agentRuntime.handoffs.task")}>
                        <code>{handoff.task}</code>
                        <span className="agent-runtime-note">
                          {handoff.expectedSchema}
                        </span>
                      </td>
                      <td data-label={t("agentRuntime.handoffs.state")}>
                        <StatusBadge status={handoff.state} />
                        <span className="agent-runtime-note">
                          {terminal
                            ? t("agentRuntime.handoffs.terminal")
                            : t("agentRuntime.handoffs.open")}
                        </span>
                      </td>
                      <td data-label={t("agentRuntime.handoffs.constraints")}>
                        <span className="agent-runtime-badge-row">
                          <Badge tone="attention">{handoff.risk}</Badge>
                          <Badge tone="info">{handoff.assurance}</Badge>
                        </span>
                        <span className="agent-runtime-note">
                          {t("agentRuntime.handoffs.revisions", {
                            spec:
                              handoff.specRevision === null
                                ? "—"
                                : handoff.specRevision,
                            graph:
                              handoff.workGraphRevision === null
                                ? "—"
                                : handoff.workGraphRevision,
                          })}
                        </span>
                        {handoff.reviewerMode ? (
                          <>
                            <span className="agent-runtime-note">
                              {t("agentRuntime.handoffs.reviewerModeValue", {
                                mode: handoff.reviewerMode,
                                specialization:
                                  handoff.reviewerSpecialization ?? "—",
                              })}
                            </span>
                            <span className="agent-runtime-note">
                              {handoff.independent === true
                                ? t("agentRuntime.handoffs.independent")
                                : handoff.independent === false
                                  ? t("agentRuntime.handoffs.notIndependent")
                                  : t("agentRuntime.value.notRecorded")}
                            </span>
                          </>
                        ) : handoff.toRole === "reviewer" ? (
                          <span className="agent-runtime-note">
                            {t("agentRuntime.handoffs.reviewerModeMissing")}
                          </span>
                        ) : null}
                      </td>
                      <td data-label={t("agentRuntime.handoffs.lease")}>
                        {handoff.leaseId ? (
                          <>
                            <code>{shortId(handoff.leaseId)}</code>
                            <span className="agent-runtime-note">
                              {t("agentRuntime.handoffs.leaseGeneration", {
                                generation: handoff.leaseGeneration ?? "—",
                              })}
                            </span>
                          </>
                        ) : (
                          <span className="muted">
                            {t("agentRuntime.value.none")}
                          </span>
                        )}
                      </td>
                      <td
                        className="muted"
                        data-label={t("agentRuntime.handoffs.timing")}
                      >
                        <span className="agent-runtime-note">
                          {t("agentRuntime.handoffs.created", {
                            date: formatTimestamp(handoff.createdAt),
                          })}
                        </span>
                        <span className="agent-runtime-note">
                          {t("agentRuntime.handoffs.updated", {
                            date: formatTimestamp(handoff.updatedAt),
                          })}
                        </span>
                        <span className="agent-runtime-note">
                          {t("agentRuntime.handoffs.expires", {
                            date: formatTimestamp(handoff.expiresAt),
                          })}
                        </span>
                      </td>
                      <td data-label={t("agentRuntime.handoffs.actions")}>
                        <div className="agent-runtime-row-actions">
                          <Button
                            size="sm"
                            onClick={() => onInspect(handoff.handoffId)}
                          >
                            {selectedId === handoff.handoffId
                              ? t("agentRuntime.handoffs.hide")
                              : t("agentRuntime.handoffs.inspect")}
                          </Button>
                          <Button
                            size="sm"
                            busy={rowBusy === "replay"}
                            disabled={busy !== null}
                            onClick={() => onReplay(handoff.handoffId)}
                          >
                            {rowBusy === "replay"
                              ? t("agentRuntime.handoffs.replaying")
                              : t("agentRuntime.handoffs.replay")}
                          </Button>
                          {cancellable ? (
                            <Button
                              size="sm"
                              variant="danger"
                              busy={rowBusy === "cancel"}
                              disabled={busy !== null}
                              onClick={() => onRequestCancel(handoff.handoffId)}
                            >
                              {rowBusy === "cancel"
                                ? t("agentRuntime.handoffs.cancelling")
                                : t("agentRuntime.handoffs.cancel")}
                            </Button>
                          ) : (
                            <span className="agent-runtime-note">
                              {t("agentRuntime.handoffs.noCancel", {
                                state: handoff.state,
                              })}
                            </span>
                          )}
                        </div>
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
          {detailLoading && (
            <p className="muted" role="status">
              {t("agentRuntime.handoffs.detailLoading")}
            </p>
          )}
          {detailError && (
            <p className="ui-callout ui-callout--danger" role="alert">
              {detailError}
            </p>
          )}
          {detail && selectedId === detail.handoff.handoffId && (
            <HandoffDetail detail={detail} />
          )}
        </>
      )}
    </Panel>
  );
}
