import { useState } from "react";
import {
  type CampaignProgress,
  CoreApiError,
  coreApi,
  type ProgressHoldRecord,
  type ProgressHoldResolution,
} from "../../coreApi";
import { formatTimestamp, shortId } from "../../format";
import { useI18n } from "../../i18n";
import { Button } from "../ui/Button";
import { Select, Textarea } from "../ui/Field";
import { Panel } from "../ui/Surface";
import { StatusBadge } from "./StatusBadge";

interface ProgressHoldFormProps {
  campaignId: string;
  hold: ProgressHoldRecord;
  onResolved: () => void | Promise<void>;
}

function ProgressHoldForm({
  campaignId,
  hold,
  onResolved,
}: ProgressHoldFormProps) {
  const { t, locale } = useI18n();
  const [resolution, setResolution] =
    useState<ProgressHoldResolution>("OPERATOR");
  const [reason, setReason] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function submit(event: React.FormEvent) {
    event.preventDefault();
    const trimmed = reason.trim();
    if (trimmed.length === 0) {
      setError(t("campaignProgress.form.reasonRequired"));
      return;
    }
    setBusy(true);
    setError(null);
    try {
      await coreApi.resolveCampaignProgressHold(campaignId, hold.workItemId, {
        resolution,
        reason: trimmed,
      });
      setReason("");
      await onResolved();
    } catch (cause) {
      setError(
        cause instanceof CoreApiError
          ? cause.message
          : t("campaignProgress.error.resolve"),
      );
    } finally {
      setBusy(false);
    }
  }

  return (
    <article
      className="progress-hold"
      aria-label={t("campaignProgress.hold.workItem", {
        id: hold.workItemId,
      })}
    >
      <div className="progress-hold-head">
        <h3>{t("campaignProgress.hold.workItem", { id: hold.workItemId })}</h3>
        <StatusBadge status={hold.state} />
      </div>
      <p>{hold.reason}</p>
      <p className="muted">
        {t("campaignProgress.hold.created", {
          date: formatTimestamp(hold.createdAt, locale),
        })}
        {hold.checkpointId
          ? ` · ${t("campaignProgress.hold.checkpoint", {
              id: shortId(hold.checkpointId),
            })}`
          : ""}
      </p>
      <form
        aria-label={t("campaignProgress.form.label", { id: hold.workItemId })}
        onSubmit={(event) => {
          void submit(event);
        }}
      >
        <Select
          label={t("campaignProgress.form.resolution")}
          value={resolution}
          disabled={busy}
          onChange={(event) =>
            setResolution(event.target.value as ProgressHoldResolution)
          }
        >
          <option value="OPERATOR">
            {t("campaignProgress.form.operator")}
          </option>
          <option value="VERIFIED_CHANGE">
            {t("campaignProgress.form.verified")}
          </option>
          <option value="CANCELLED">
            {t("campaignProgress.form.cancelled")}
          </option>
        </Select>
        <Textarea
          label={t("campaignProgress.form.reason")}
          value={reason}
          maxLength={2000}
          placeholder={t("campaignProgress.form.reasonPlaceholder")}
          disabled={busy}
          onChange={(event) => setReason(event.target.value)}
        />
        {error && (
          <p className="error" role="alert">
            {error}
          </p>
        )}
        <Button type="submit" size="sm" busy={busy} disabled={busy}>
          {busy
            ? t("campaignProgress.form.resolving")
            : t("campaignProgress.form.submit")}
        </Button>
      </form>
    </article>
  );
}

interface CampaignProgressHoldsProps {
  campaignId: string;
  progress: CampaignProgress | null;
  error: string | null;
  onResolved: () => void | Promise<void>;
}

export function CampaignProgressHolds({
  campaignId,
  progress,
  error,
  onResolved,
}: CampaignProgressHoldsProps) {
  const { t } = useI18n();
  const openHolds = progress?.openHolds ?? [];
  const workItems = progress?.state
    ? Object.values(progress.state.workItems).sort((left, right) =>
        left.workItemId.localeCompare(right.workItemId),
      )
    : [];

  return (
    <Panel
      className="campaign-progress-holds"
      data-testid="campaign-progress-holds"
    >
      <div className="section-heading">
        <h2>{t("campaignProgress.title")}</h2>
        {progress && (
          <span className="muted">
            {t("campaignProgress.summary", {
              open: openHolds.length,
              tracked: workItems.length,
            })}
          </span>
        )}
      </div>
      <p className="muted">{t("campaignProgress.description")}</p>
      {error && (
        <p className="error" role="alert">
          {error}
        </p>
      )}
      {!error && progress && openHolds.length === 0 && (
        <p className="muted">{t("campaignProgress.empty")}</p>
      )}
      {openHolds.map((hold) => (
        <ProgressHoldForm
          key={hold.holdId}
          campaignId={campaignId}
          hold={hold}
          onResolved={onResolved}
        />
      ))}
      {workItems.length > 0 && (
        <div className="progress-hold-workitems">
          <h3>{t("campaignProgress.tracked.title")}</h3>
          <ul>
            {workItems.map((item) => (
              <li key={item.workItemId}>
                {t("campaignProgress.tracked.item", {
                  id: item.workItemId,
                  stagnant: item.stagnantCheckpoints,
                  replans: item.unsuccessfulReplans,
                  advances: item.verifiedAdvances,
                })}
              </li>
            ))}
          </ul>
        </div>
      )}
    </Panel>
  );
}
