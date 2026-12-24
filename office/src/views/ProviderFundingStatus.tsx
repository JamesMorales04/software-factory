import { Badge } from "../components/ui/Badge";
import { Button } from "../components/ui/Button";
import { LoadingState } from "../components/ui/Surface";
import { coreApi, type SubscriptionFundingStatus } from "../coreApi";
import { useCoreResource } from "../hooks/useCoreResource";
import { useI18n } from "../i18n";
import { errorMessage, isSubscriptionProvider } from "../lib/errors";

export function ProviderFundingStatus({ provider }: { provider: string }) {
  const { t } = useI18n();
  const supported = isSubscriptionProvider(provider);
  const { state, reload } = useCoreResource<SubscriptionFundingStatus>({
    load: () => coreApi.getSubscriptionFunding(provider),
    resourceKey: provider,
    enabled: supported,
    notFoundAsUnavailable: false,
  });

  if (!supported) return null;

  if (state.status === "loading" || state.status === "unavailable") {
    return (
      <section className="settings-provider-funding" aria-busy="true">
        <h3>{t("settings.funding.title")}</h3>
        <LoadingState label={t("settings.funding.loading")} />
      </section>
    );
  }
  if (state.status === "error") {
    return (
      <section className="settings-provider-funding">
        <h3>{t("settings.funding.title")}</h3>
        <p className="muted">{t("settings.funding.unavailable")}</p>
        <p className="muted" role="alert">
          {errorMessage(state.cause, t("settings.funding.error"))}
        </p>
        <Button size="sm" onClick={reload}>
          {t("common.retry")}
        </Button>
      </section>
    );
  }

  const status = state.data;
  return (
    <section
      className="settings-provider-funding"
      data-testid="provider-funding-status"
    >
      <div className="section-heading">
        <h3>{t("settings.funding.title")}</h3>
        <Badge tone="neutral">{status.scope}</Badge>
      </div>
      <p className="muted">{t("settings.funding.hint")}</p>
      <dl className="request-facts">
        <div>
          <dt>{t("request.funding.route")}</dt>
          <dd>
            <code>{status.route}</code>
          </dd>
        </div>
        <div>
          <dt>{t("settings.funding.configured")}</dt>
          <dd>{status.configured ? t("common.yes") : t("common.no")}</dd>
        </div>
        <div>
          <dt>{t("settings.funding.enabled")}</dt>
          <dd>{status.enabled ? t("common.yes") : t("common.no")}</dd>
        </div>
        <div>
          <dt>{t("request.funding.providerEvidence")}</dt>
          <dd>
            {status.coreVerifiable
              ? t("request.funding.providerEvidenceVerified")
              : t("request.funding.providerEvidenceMissing")}
          </dd>
        </div>
        <div>
          <dt>{t("request.funding.guard")}</dt>
          <dd>
            {status.admissible
              ? t("request.funding.guardSatisfiedShort")
              : t("request.funding.guardNotSatisfied")}
          </dd>
        </div>
        <div>
          <dt>{t("request.funding.extraUsage")}</dt>
          <dd>
            <code>{status.extraUsage}</code>
          </dd>
        </div>
        <div>
          <dt>{t("request.funding.missingEvidence")}</dt>
          <dd>
            {status.missingEvidence.length === 0 ? (
              <span className="muted">{t("common.none")}</span>
            ) : (
              <ul className="request-value-list">
                {status.missingEvidence.map((item) => (
                  <li key={item}>
                    <code>{item}</code>
                  </li>
                ))}
              </ul>
            )}
          </dd>
        </div>
      </dl>
      <p className="muted">{status.note}</p>
    </section>
  );
}
