import { StatusBadge } from "../../components/office/StatusBadge";
import { EmptyState, Panel } from "../../components/ui/Surface";
import type {
  Campaign,
  CampaignDetail as CampaignDetailData,
  LeadRequestProjection,
  ProviderSession,
} from "../../coreApi";
import { formatTimestamp, shortId } from "../../format";
import { useI18n } from "../../i18n";

export function CampaignEventsPanel({
  campaign,
  detail,
  lead,
  leadBlocked,
  leadFailed,
  unresolvedSessions,
  unconfirmedTermination,
}: {
  campaign: Campaign;
  detail: CampaignDetailData;
  lead: LeadRequestProjection | null;
  leadBlocked: boolean;
  leadFailed: boolean;
  unresolvedSessions: ProviderSession[];
  unconfirmedTermination: ProviderSession[];
}) {
  const { t, locale } = useI18n();
  const cancelEvent = detail.events.find(
    (event) => event.kind === "campaign.cancelled",
  );
  return (
    <>
      <Panel>
        <div className="section-heading">
          <h2>{t("campaignDetail.events.cancelTitle")}</h2>
          <StatusBadge status={campaign.status} />
        </div>
        <p>
          {t("campaignDetail.events.campaignState")}{" "}
          <StatusBadge status={campaign.status} />
        </p>
        {cancelEvent ? (
          <p>
            <strong>{cancelEvent.kind}</strong> {cancelEvent.detail} ·{" "}
            <span className="muted">
              {formatTimestamp(cancelEvent.recorded_at, locale)}
            </span>
          </p>
        ) : (
          <p className="muted">{t("campaignDetail.events.noCancel")}</p>
        )}
        {leadBlocked && lead && (
          <p className="warning">
            {t("campaignDetail.events.leadBlocked", {
              id: shortId(lead.request.id),
              reason: lead.request.failure_reason ?? "",
            })}
          </p>
        )}
        {leadFailed && lead && (
          <p className="error">
            {t("campaignDetail.events.leadFailed", {
              id: shortId(lead.request.id),
              reason:
                lead.request.failure_reason ??
                t("campaignDetail.events.noFailureReason"),
            })}
          </p>
        )}
        <p>
          {t("campaignDetail.events.summary", {
            unresolved: unresolvedSessions.length,
            unconfirmed: unconfirmedTermination.length,
          })}
        </p>
        {unconfirmedTermination.length > 0 && (
          <p className="warning">
            {t("campaignDetail.events.terminationWarning", {
              ids: unconfirmedTermination
                .map((session) => shortId(session.session_record_id))
                .join(", "),
            })}
          </p>
        )}
        {campaign.status !== "CANCELLED" && unresolvedSessions.length === 0 && (
          <p className="muted">{t("campaignDetail.events.noUnresolved")}</p>
        )}
      </Panel>
      <Panel>
        <div className="section-heading">
          <h2>{t("campaignDetail.events.title")}</h2>
          <span className="muted">
            {t("campaignDetail.events.count", {
              count: detail.events.length,
            })}
          </span>
        </div>
        {detail.events.length === 0 ? (
          <EmptyState
            title={t("campaignDetail.events.emptyTitle")}
            description={t("campaignDetail.events.emptyDescription")}
          />
        ) : (
          <ul className="events">
            {detail.events
              .slice()
              .reverse()
              .map((event) => (
                <li key={event.sequence}>
                  <div className="event-head">
                    <code>#{event.sequence}</code>
                    <strong>{event.kind}</strong>
                    <span className="muted">
                      {shortId(event.subject_id)} ·{" "}
                      {formatTimestamp(event.recorded_at, locale)}
                    </span>
                  </div>
                  <p className="event-detail">{event.detail}</p>
                </li>
              ))}
          </ul>
        )}
      </Panel>
    </>
  );
}
