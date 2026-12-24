import type { ProviderExtraUsageView } from "../../coreApi";
import { useI18n } from "../../i18n";
import { Button } from "../ui/Button";
import { Checkbox } from "../ui/Field";

export type ExtraUsageLoadState = "idle" | "loading" | "ready" | "error";

export function RequestSubscriptionSection({
  providerLabel,
  state,
  view,
  error,
  confirmed,
  busy,
  offline,
  onToggle,
  onRetry,
  onSaveDeclaration,
  onRevokeDeclaration,
  onConfirmSubscription,
}: {
  providerLabel: string;
  state: ExtraUsageLoadState;
  view: ProviderExtraUsageView | null;
  error: unknown;
  confirmed: boolean;
  busy: string | null;
  offline: boolean;
  onToggle: (checked: boolean) => void;
  onRetry: () => void;
  onSaveDeclaration: () => void;
  onRevokeDeclaration: () => void;
  onConfirmSubscription: () => void;
}) {
  const { t, formatDate } = useI18n();
  const actionDisabled = busy !== null || offline;
  const persisted = view?.active === true && view.declaration !== null;

  return (
    <details className="request-subscription">
      <summary>{t("request.subscription.title")}</summary>
      <p className="muted">
        {t("request.subscription.help", { provider: providerLabel })}
      </p>
      {state === "loading" || state === "idle" ? (
        <p className="muted" role="status">
          {t("request.subscription.loading")}
        </p>
      ) : state === "error" ? (
        <div className="ui-callout ui-callout--danger" role="alert">
          <p>
            {error instanceof Error && error.message !== ""
              ? error.message
              : t("request.subscription.error")}
          </p>
          <Button
            size="sm"
            variant="secondary"
            disabled={busy !== null}
            onClick={onRetry}
          >
            {t("common.retry")}
          </Button>
        </div>
      ) : persisted && view?.declaration ? (
        <>
          <p className="muted" role="status">
            {t("request.subscription.persisted", {
              provider: providerLabel,
              date: formatDate(view.declaration.declaredAt),
            })}
          </p>
          <p className="muted">{t("request.subscription.persistedHelp")}</p>
          <Button
            variant="secondary"
            disabled={actionDisabled}
            onClick={onRevokeDeclaration}
          >
            {busy === "extra-usage"
              ? t("request.subscription.saving")
              : t("request.subscription.revoke")}
          </Button>
        </>
      ) : (
        <>
          <Checkbox
            label={t("request.subscription.confirm")}
            checked={confirmed}
            onChange={(event) => onToggle(event.target.checked)}
            disabled={actionDisabled}
          />
          <Button
            variant="secondary"
            disabled={actionDisabled || !confirmed}
            onClick={onSaveDeclaration}
          >
            {busy === "extra-usage"
              ? t("request.subscription.saving")
              : t("request.subscription.saveOnce")}
          </Button>
        </>
      )}
      <Button
        variant="secondary"
        disabled={
          actionDisabled ||
          state === "error" ||
          state === "loading" ||
          state === "idle" ||
          (!persisted && !confirmed)
        }
        onClick={onConfirmSubscription}
      >
        {busy === "subscription"
          ? t("request.subscription.saving")
          : t("request.subscription.save")}
      </Button>
    </details>
  );
}
