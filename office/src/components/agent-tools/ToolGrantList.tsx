import { useEffect, useRef, useState } from "react";
import type { AgentToolGrant, AgentToolGrantState } from "../../coreApi";
import { formatTimestamp, shortId } from "../../format";
import { useI18n } from "../../i18n";
import { Badge, type BadgeTone } from "../ui/Badge";
import { Button } from "../ui/Button";
import { Input } from "../ui/Field";
import { ToolScopeSummary } from "./ToolScope";

function grantTone(state: AgentToolGrantState): BadgeTone {
  if (state === "ACTIVE") return "info";
  if (state === "CONSUMED") return "success";
  if (state === "EXPIRED") return "attention";
  return "danger";
}

export function ToolGrantList({
  grants,
  loading,
  error,
  busy,
  notice,
  onRevoke,
  emptyMessage,
}: {
  grants: AgentToolGrant[];
  loading: boolean;
  error: string | null;
  busy: boolean;
  notice: string | null;
  onRevoke: (grantId: string, reason: string) => Promise<boolean>;
  emptyMessage?: string;
}) {
  const { t, locale } = useI18n();
  const [target, setTarget] = useState<AgentToolGrant | null>(null);
  const [reason, setReason] = useState("");
  const [reasonError, setReasonError] = useState<string | null>(null);
  const confirmRef = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    if (target) confirmRef.current?.focus();
  }, [target]);

  async function revoke() {
    if (!target) return;
    if (reason.trim() === "") {
      setReasonError(t("toolGrants.grants.reasonRequired"));
      return;
    }
    const accepted = await onRevoke(target.grantId, reason.trim());
    if (accepted) {
      setTarget(null);
      setReason("");
    }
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
      {loading && grants.length === 0 && (
        <p className="muted" role="status">
          {t("toolGrants.grants.loading")}
        </p>
      )}
      {!loading && !error && grants.length === 0 && (
        <p className="muted">{emptyMessage ?? t("toolGrants.grants.empty")}</p>
      )}

      {grants.length > 0 && (
        <div className="table-responsive tool-grants-table">
          <table>
            <caption className="ui-visually-hidden">
              {t("toolGrants.grants.tableCaption")}
            </caption>
            <thead>
              <tr>
                <th scope="col">{t("toolGrants.grants.grant")}</th>
                <th scope="col">{t("toolGrants.grants.campaign")}</th>
                <th scope="col">{t("toolGrants.grants.roleSession")}</th>
                <th scope="col">{t("toolGrants.grants.toolSource")}</th>
                <th scope="col">{t("toolGrants.grants.class")}</th>
                <th scope="col">{t("toolGrants.grants.scope")}</th>
                <th scope="col">{t("toolGrants.grants.ttl")}</th>
                <th scope="col">{t("toolGrants.grants.state")}</th>
                <th scope="col">{t("toolGrants.grants.actions")}</th>
              </tr>
            </thead>
            <tbody>
              {grants.map((grant) => (
                <tr key={grant.grantId}>
                  <th scope="row" data-label={t("toolGrants.grants.grant")}>
                    <code title={grant.grantId}>{shortId(grant.grantId)}</code>
                    <br />
                    <span className="muted">
                      {t("toolGrants.grants.policyRevision", {
                        revision: grant.policyRevision,
                      })}
                    </span>
                  </th>
                  <td data-label={t("toolGrants.grants.campaign")}>
                    <code title={grant.campaignId}>
                      {shortId(grant.campaignId)}
                    </code>
                    <br />
                    <span className="muted">
                      {t("toolGrants.grants.attempt", {
                        attempt: shortId(grant.attemptId),
                      })}
                    </span>
                    {grant.workUnitId && (
                      <>
                        <br />
                        <span className="muted">
                          {t("toolGrants.grants.workUnit", {
                            unit: shortId(grant.workUnitId),
                          })}
                        </span>
                      </>
                    )}
                  </td>
                  <td data-label={t("toolGrants.grants.roleSession")}>
                    {grant.role}
                    <br />
                    <span className="muted" title={grant.sessionId}>
                      {shortId(grant.sessionId)}
                    </span>
                  </td>
                  <td data-label={t("toolGrants.grants.toolSource")}>
                    <code>{grant.toolId}</code>
                    <br />
                    <span className="muted">{grant.sourceId}</span>
                  </td>
                  <td data-label={t("toolGrants.grants.class")}>
                    {grant.capabilityClass}
                  </td>
                  <td data-label={t("toolGrants.grants.scope")}>
                    <ToolScopeSummary scope={grant.scope} compact />
                  </td>
                  <td data-label={t("toolGrants.grants.ttl")}>
                    {formatTimestamp(grant.expiresAt, locale)}
                    <br />
                    <span className="muted">
                      {t("toolGrants.grants.issued", {
                        date: formatTimestamp(grant.issuedAt, locale),
                      })}
                    </span>
                  </td>
                  <td data-label={t("toolGrants.grants.state")}>
                    <Badge tone={grantTone(grant.state)}>
                      {t(
                        `toolGrants.grantState.${grant.state}` as
                          | "toolGrants.grantState.ACTIVE"
                          | "toolGrants.grantState.CONSUMED"
                          | "toolGrants.grantState.EXPIRED"
                          | "toolGrants.grantState.REVOKED",
                      )}
                    </Badge>
                    {grant.revokeReason && (
                      <>
                        <br />
                        <span className="muted">{grant.revokeReason}</span>
                      </>
                    )}
                  </td>
                  <td data-label={t("toolGrants.grants.actions")}>
                    {grant.state === "ACTIVE" ? (
                      <Button
                        size="sm"
                        variant="danger"
                        disabled={busy}
                        onClick={() => {
                          setTarget(grant);
                          setReason("");
                          setReasonError(null);
                        }}
                      >
                        {t("toolGrants.grants.revoke")}
                      </Button>
                    ) : (
                      <span className="muted">
                        {t("toolGrants.grants.terminal")}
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
        <div className="ui-callout ui-callout--danger" role="alert">
          <h3>
            {t("toolGrants.grants.confirmRevokeTitle", {
              tool: target.toolId,
            })}
          </h3>
          <p>{t("toolGrants.grants.confirmRevokeEffect")}</p>
          <p className="muted">
            {t("toolGrants.grants.confirmRevokeIdentity", {
              grant: target.grantId,
              attempt: target.attemptId,
            })}
          </p>
          <Input
            label={t("toolGrants.grants.reason")}
            value={reason}
            onChange={(event) => {
              setReason(event.target.value);
              setReasonError(null);
            }}
            error={reasonError}
            help={t("toolGrants.grants.reasonHelp")}
            maxLength={2_048}
            autoComplete="off"
          />
          <div className="row">
            <Button
              ref={confirmRef}
              variant="danger"
              busy={busy}
              disabled={busy || reason.trim() === ""}
              onClick={() => void revoke()}
            >
              {t("toolGrants.grants.confirmRevokeAction")}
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
