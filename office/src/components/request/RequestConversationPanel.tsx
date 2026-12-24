import { Link } from "react-router-dom";
import type {
  FrozenLeadPlanRecord,
  IntakeMessage,
  IntakeRequestProjection,
  IntakeRequestSummary,
  LeadPlanProposalView,
} from "../../coreApi";
import { shortId } from "../../format";
import { useI18n } from "../../i18n";
import { IntakeStateBadge } from "../../views/RequestState";
import { Button, buttonClass } from "../ui/Button";
import { Textarea } from "../ui/Field";
import { EmptyState, Panel } from "../ui/Surface";

function messageRoleLabel(
  role: string,
  t: ReturnType<typeof useI18n>["t"],
): string {
  if (role === "operator") return t("request.conversation.roleOperator");
  if (role === "system") return t("request.conversation.roleSystem");
  return role.replaceAll("_", " ");
}

export function RequestConversationPanel({
  data,
  canFollowUp,
  canMessage,
  followUpRequest,
  messageBody,
  onMessageBodyChange,
  onSendMessage,
  busy,
  offline,
}: {
  data: Pick<
    IntakeRequestProjection,
    "messages" | "parentRequestId" | "plan"
  > & {
    messages: IntakeMessage[];
    parentRequestId?: string | null;
    plan: FrozenLeadPlanRecord | null;
    proposal?: LeadPlanProposalView | null;
  };
  canFollowUp: boolean;
  canMessage: boolean;
  followUpRequest: IntakeRequestSummary | null;
  messageBody: string;
  onMessageBodyChange: (value: string) => void;
  onSendMessage: (event: React.FormEvent) => void;
  busy: string | null;
  offline: boolean;
}) {
  const { t, formatDate, formatNumber } = useI18n();
  const followUp = followUpRequest;
  return (
    <Panel className="request-panel">
      <div className="section-heading">
        <h2>{t("request.conversation.title")}</h2>
        <span className="muted">
          {t("request.conversation.count", {
            count: formatNumber(data.messages.length),
          })}
        </span>
      </div>
      <p className="muted">
        {canFollowUp
          ? t("request.conversation.followUpDescription")
          : t("request.conversation.description")}
      </p>
      {data.parentRequestId && (
        <p className="muted request-follow-up-parent">
          {t("request.conversation.followUpFrom")}{" "}
          <Link to={`/requests/${encodeURIComponent(data.parentRequestId)}`}>
            {shortId(data.parentRequestId)}
          </Link>
        </p>
      )}
      {followUp && (
        <div className="ui-callout request-follow-up" role="status">
          <p>
            {t("request.conversation.followUpCreated")}{" "}
            <IntakeStateBadge state={followUp.state} />
          </p>
          <Link
            className={buttonClass("secondary")}
            to={`/requests/${encodeURIComponent(followUp.id)}`}
          >
            {t("request.conversation.openFollowUp")}
          </Link>
        </div>
      )}
      {data.messages.length === 0 ? (
        <EmptyState
          title={t("request.conversation.emptyTitle")}
          description={t("request.conversation.emptyDescription")}
        />
      ) : (
        <ol className="request-messages">
          {data.messages.map((message) => (
            <li
              key={message.id}
              className={`request-message request-message--${message.role}`}
            >
              <div className="request-message-head">
                <strong>{messageRoleLabel(message.role, t)}</strong>
                <time dateTime={message.createdAt}>
                  {formatDate(message.createdAt)}
                </time>
              </div>
              <p className="request-message-body">{message.body}</p>
            </li>
          ))}
        </ol>
      )}
      {canMessage ? (
        <form
          className="request-message-form"
          onSubmit={(event) => onSendMessage(event)}
        >
          <Textarea
            label={
              canFollowUp
                ? t("request.conversation.followUpLabel")
                : t("request.conversation.messageLabel")
            }
            value={messageBody}
            onChange={(event) => onMessageBodyChange(event.target.value)}
            placeholder={
              canFollowUp
                ? t("request.conversation.followUpPlaceholder")
                : t("request.conversation.messagePlaceholder")
            }
            disabled={offline}
          />
          <div className="request-form-actions">
            <Button
              type="submit"
              disabled={busy !== null || offline || messageBody.trim() === ""}
            >
              {busy === "message"
                ? t("request.conversation.sending")
                : canFollowUp
                  ? t("request.conversation.startFollowUp")
                  : t("request.conversation.send")}
            </Button>
          </div>
        </form>
      ) : followUp !== null ? (
        <p className="muted">{t("request.conversation.followUpExists")}</p>
      ) : data.plan !== null ? (
        <p className="muted">{t("request.conversation.frozen")}</p>
      ) : (
        <p className="muted">{t("request.conversation.terminal")}</p>
      )}
    </Panel>
  );
}
