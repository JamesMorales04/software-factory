import { useEffect, useRef, useState } from "react";
import type { AgentToolOwnerRequestRecord } from "../../coreApi";
import { formatTimestamp, shortId } from "../../format";
import { useI18n } from "../../i18n";
import { Badge, type BadgeTone } from "../ui/Badge";
import { Button } from "../ui/Button";
import { Input } from "../ui/Field";
import { ToolScopeSummary } from "./ToolScope";

function stateTone(state: string): BadgeTone {
  if (state === "APPROVED") return "success";
  if (state === "DENIED") return "danger";
  if (state === "PENDING") return "attention";
  return "neutral";
}

function stateKey(
  state: string,
):
  | "toolGrants.ownerState.PENDING"
  | "toolGrants.ownerState.APPROVED"
  | "toolGrants.ownerState.DENIED"
  | "toolGrants.ownerState.EXPIRED" {
  if (state === "APPROVED") return "toolGrants.ownerState.APPROVED";
  if (state === "DENIED") return "toolGrants.ownerState.DENIED";
  if (state === "EXPIRED") return "toolGrants.ownerState.EXPIRED";
  return "toolGrants.ownerState.PENDING";
}

export function ToolOwnerRequestList({
  requests,
  loading,
  error,
  busy,
  notice,
  onDecide,
  emptyMessage,
}: {
  requests: AgentToolOwnerRequestRecord[];
  loading: boolean;
  error: string | null;
  busy: boolean;
  notice: string | null;
  onDecide: (
    ownerRequestId: string,
    approve: boolean,
    reason: string,
  ) => Promise<boolean>;
  emptyMessage?: string;
}) {
  const { t, locale } = useI18n();
  const [target, setTarget] = useState<{
    request: AgentToolOwnerRequestRecord;
    approve: boolean;
  } | null>(null);
  const [reason, setReason] = useState("");
  const [reasonError, setReasonError] = useState<string | null>(null);
  const confirmRef = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    if (target) confirmRef.current?.focus();
  }, [target]);

  async function decide() {
    if (!target) return;
    if (reason.trim() === "") {
      setReasonError(t("toolGrants.owner.reasonRequired"));
      return;
    }
    const accepted = await onDecide(
      target.request.ownerRequestId,
      target.approve,
      reason.trim(),
    );
    if (accepted) {
      setTarget(null);
      setReason("");
    }
  }

  function requestLabel(request: AgentToolOwnerRequestRecord): string {
    return request.toolId ?? request.capabilityClass ?? "—";
  }

  return (
    <div className="tool-grants-list">
      {error && (
        <div className="ui-callout ui-callout--danger" role="alert">
          <p>{error}</p>
        </div>
      )}
      {notice && (
        <p className="notice" role="status">
          {notice}
        </p>
      )}
      {loading && requests.length === 0 && (
        <p className="muted" role="status">
          {t("toolGrants.owner.loading")}
        </p>
      )}
      {!loading && !error && requests.length === 0 && (
        <p className="muted">{emptyMessage ?? t("toolGrants.owner.empty")}</p>
      )}

      {requests.length > 0 && (
        <div className="table-responsive tool-grants-table">
          <table>
            <caption className="ui-visually-hidden">
              {t("toolGrants.owner.tableCaption")}
            </caption>
            <thead>
              <tr>
                <th scope="col">{t("toolGrants.owner.request")}</th>
                <th scope="col">{t("toolGrants.owner.campaign")}</th>
                <th scope="col">{t("toolGrants.owner.toolClass")}</th>
                <th scope="col">{t("toolGrants.owner.scope")}</th>
                <th scope="col">{t("toolGrants.owner.policy")}</th>
                <th scope="col">{t("toolGrants.owner.expiry")}</th>
                <th scope="col">{t("toolGrants.owner.state")}</th>
                <th scope="col">{t("toolGrants.owner.actions")}</th>
              </tr>
            </thead>
            <tbody>
              {requests.map((request) => (
                <tr key={request.ownerRequestId}>
                  <th scope="row" data-label={t("toolGrants.owner.request")}>
                    <code title={request.ownerRequestId}>
                      {shortId(request.ownerRequestId)}
                    </code>
                    <br />
                    <span className="muted">
                      {t("toolGrants.owner.created", {
                        date: formatTimestamp(request.createdAt, locale),
                      })}
                    </span>
                  </th>
                  <td data-label={t("toolGrants.owner.campaign")}>
                    <code title={request.campaignId}>
                      {shortId(request.campaignId)}
                    </code>
                  </td>
                  <td data-label={t("toolGrants.owner.toolClass")}>
                    {request.toolId ? (
                      <code>{request.toolId}</code>
                    ) : (
                      <span className="muted">
                        {t("toolGrants.owner.anyTool")}
                      </span>
                    )}
                    <br />
                    <strong>{request.capabilityClass ?? "—"}</strong>
                  </td>
                  <td data-label={t("toolGrants.owner.scope")}>
                    <ToolScopeSummary scope={request.requestedScope} compact />
                  </td>
                  <td data-label={t("toolGrants.owner.policy")}>
                    {t("toolGrants.owner.policyRevision", {
                      revision: request.policyRevision,
                    })}
                  </td>
                  <td data-label={t("toolGrants.owner.expiry")}>
                    {formatTimestamp(request.expiresAt, locale)}
                  </td>
                  <td data-label={t("toolGrants.owner.state")}>
                    <Badge tone={stateTone(request.state)}>
                      {t(stateKey(request.state))}
                    </Badge>
                    {request.decidedBy && (
                      <>
                        <br />
                        <span className="muted">
                          {t("toolGrants.owner.decided", {
                            actor: request.decidedBy,
                            date: formatTimestamp(
                              request.decidedAt ?? "",
                              locale,
                            ),
                          })}
                        </span>
                      </>
                    )}
                    {request.decisionReason && (
                      <>
                        <br />
                        <span className="muted">{request.decisionReason}</span>
                      </>
                    )}
                  </td>
                  <td data-label={t("toolGrants.owner.actions")}>
                    {request.state === "PENDING" ? (
                      <div className="tool-grants-row-actions">
                        <Button
                          size="sm"
                          variant="primary"
                          disabled={busy}
                          onClick={() => {
                            setTarget({ request, approve: true });
                            setReason("");
                            setReasonError(null);
                          }}
                        >
                          {t("toolGrants.owner.approve")}
                        </Button>
                        <Button
                          size="sm"
                          variant="danger"
                          disabled={busy}
                          onClick={() => {
                            setTarget({ request, approve: false });
                            setReason("");
                            setReasonError(null);
                          }}
                        >
                          {t("toolGrants.owner.deny")}
                        </Button>
                      </div>
                    ) : (
                      <span className="muted">
                        {t("toolGrants.owner.terminal")}
                      </span>
                    )}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}

      {target && (
        <div
          className={
            target.approve
              ? "ui-callout ui-callout--attention"
              : "ui-callout ui-callout--danger"
          }
          role="alert"
        >
          <h3>
            {t(
              target.approve
                ? "toolGrants.owner.confirmApproveTitle"
                : "toolGrants.owner.confirmDenyTitle",
              { tool: requestLabel(target.request) },
            )}
          </h3>
          <p>
            {t(
              target.approve
                ? "toolGrants.owner.confirmApproveEffect"
                : "toolGrants.owner.confirmDenyEffect",
            )}
          </p>
          <p className="muted">{t("toolGrants.owner.deliveryNote")}</p>
          <p className="muted">{t("toolGrants.owner.policyRaceNote")}</p>
          <Input
            label={t("toolGrants.owner.reason")}
            value={reason}
            onChange={(event) => {
              setReason(event.target.value);
              setReasonError(null);
            }}
            error={reasonError}
            help={t("toolGrants.owner.reasonHelp")}
            maxLength={2_048}
            autoComplete="off"
          />
          <div className="row">
            <Button
              ref={confirmRef}
              variant={target.approve ? "primary" : "danger"}
              busy={busy}
              disabled={busy || reason.trim() === ""}
              onClick={() => void decide()}
            >
              {t(
                target.approve
                  ? "toolGrants.owner.confirmApproveAction"
                  : "toolGrants.owner.confirmDenyAction",
              )}
            </Button>
            <Button disabled={busy} onClick={() => setTarget(null)}>
              {t("common.cancel")}
            </Button>
          </div>
        </div>
      )}
    </div>
  );
}
