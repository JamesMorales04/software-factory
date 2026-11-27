import type {
  AgentToolRequestRecord,
  AgentToolRequestState,
} from "../../coreApi";
import { formatTimestamp, shortId } from "../../format";
import { type MessageKey, useI18n } from "../../i18n";
import { Badge, type BadgeTone } from "../ui/Badge";
import { ToolScopeSummary } from "./ToolScope";

function requestTone(state: AgentToolRequestState): BadgeTone {
  if (state === "AUTO_GRANTED" || state === "RESOLVED") return "success";
  if (state === "BLOCKED" || state === "DENIED") return "danger";
  if (
    state === "OWNER_PENDING" ||
    state === "REPLAN_REQUIRED" ||
    state === "ESCALATED"
  ) {
    return "attention";
  }
  return "neutral";
}

/**
 * S2d's auto-replan correction adds this field to the request record. It is
 * read defensively until the final S2d binding is rebased and regenerated.
 */
type AgentToolRequestWithReplan = AgentToolRequestRecord & {
  replanHandoffId?: string | null;
};

function replanHandoffId(request: AgentToolRequestRecord): string | null {
  const value = (request as AgentToolRequestWithReplan).replanHandoffId;
  return typeof value === "string" && value !== "" ? value : null;
}

const STATE_KEYS: Record<AgentToolRequestState, MessageKey> = {
  REPLAN_REQUIRED: "toolGrants.requestState.REPLAN_REQUIRED",
  AUTO_GRANTED: "toolGrants.requestState.AUTO_GRANTED",
  OWNER_PENDING: "toolGrants.requestState.OWNER_PENDING",
  ESCALATED: "toolGrants.requestState.ESCALATED",
  BLOCKED: "toolGrants.requestState.BLOCKED",
  RESOLVED: "toolGrants.requestState.RESOLVED",
  DENIED: "toolGrants.requestState.DENIED",
};

export function ToolRequestList({
  requests,
  loading,
  error,
  emptyMessage,
}: {
  requests: AgentToolRequestRecord[];
  loading: boolean;
  error: string | null;
  emptyMessage?: string;
}) {
  const { t } = useI18n();
  return (
    <div className="tool-grants-list">
      {error && (
        <div className="ui-callout ui-callout--danger" role="alert">
          <p>{error}</p>
        </div>
      )}
      {loading && requests.length === 0 && (
        <p className="muted" role="status">
          {t("toolGrants.requests.loading")}
        </p>
      )}
      {!loading && !error && requests.length === 0 && (
        <p className="muted">
          {emptyMessage ?? t("toolGrants.requests.empty")}
        </p>
      )}
      {requests.length > 0 && (
        <div className="table-responsive tool-grants-table">
          <table>
            <caption className="ui-visually-hidden">
              {t("toolGrants.requests.tableCaption")}
            </caption>
            <thead>
              <tr>
                <th scope="col">{t("toolGrants.requests.request")}</th>
                <th scope="col">{t("toolGrants.requests.roleAttempt")}</th>
                <th scope="col">{t("toolGrants.requests.toolClass")}</th>
                <th scope="col">{t("toolGrants.requests.scope")}</th>
                <th scope="col">{t("toolGrants.requests.state")}</th>
                <th scope="col">{t("toolGrants.requests.policy")}</th>
                <th scope="col">{t("toolGrants.requests.updated")}</th>
              </tr>
            </thead>
            <tbody>
              {requests.map((request) => (
                <tr key={request.requestId}>
                  <th scope="row" data-label={t("toolGrants.requests.request")}>
                    <code title={request.requestId}>
                      {shortId(request.requestId)}
                    </code>
                    <br />
                    <span className="muted">{request.reason}</span>
                  </th>
                  <td data-label={t("toolGrants.requests.roleAttempt")}>
                    {request.role}
                    <br />
                    <span className="muted">
                      {t("toolGrants.requests.attempt", {
                        attempt: shortId(request.attemptId),
                      })}
                    </span>
                  </td>
                  <td data-label={t("toolGrants.requests.toolClass")}>
                    {request.toolId ? (
                      <code>{request.toolId}</code>
                    ) : (
                      <span className="muted">
                        {t("toolGrants.requests.anyTool")}
                      </span>
                    )}
                    <br />
                    <strong>{request.capabilityClass ?? "—"}</strong>
                  </td>
                  <td data-label={t("toolGrants.requests.scope")}>
                    <ToolScopeSummary scope={request.requestedScope} compact />
                  </td>
                  <td data-label={t("toolGrants.requests.state")}>
                    <Badge tone={requestTone(request.state)}>
                      {t(STATE_KEYS[request.state])}
                    </Badge>
                    <br />
                    <span className="muted">{request.reasonCode}</span>
                    <br />
                    <span className="muted">
                      {t("toolGrants.requests.replans", {
                        count: request.replanCount,
                      })}
                    </span>
                    {(request.state === "REPLAN_REQUIRED" ||
                      request.state === "ESCALATED") && (
                      <p className="muted tool-grants-request-note">
                        {t(
                          request.state === "REPLAN_REQUIRED"
                            ? replanHandoffId(request)
                              ? "toolGrants.requests.replanNoteHandoff"
                              : "toolGrants.requests.replanNote"
                            : "toolGrants.requests.escalatedNote",
                          { handoff: shortId(replanHandoffId(request) ?? "") },
                        )}
                      </p>
                    )}
                  </td>
                  <td data-label={t("toolGrants.requests.policy")}>
                    {t("toolGrants.requests.policyRevision", {
                      revision: request.policyRevision,
                    })}
                    {request.grantId && (
                      <>
                        <br />
                        <code title={request.grantId}>
                          {t("toolGrants.requests.grant", {
                            grant: shortId(request.grantId),
                          })}
                        </code>
                      </>
                    )}
                    {request.ownerRequestId && (
                      <>
                        <br />
                        <code title={request.ownerRequestId}>
                          {t("toolGrants.requests.ownerRequest", {
                            request: shortId(request.ownerRequestId),
                          })}
                        </code>
                      </>
                    )}
                  </td>
                  <td data-label={t("toolGrants.requests.updated")}>
                    {formatTimestamp(request.updatedAt)}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </div>
  );
}
