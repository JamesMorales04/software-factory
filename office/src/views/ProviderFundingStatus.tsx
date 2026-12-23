import { useEffect, useState } from "react";
import { Badge } from "../components/ui/Badge";
import { coreApi, type ProviderFundingStatusView } from "../coreApi";
import { useI18n } from "../i18n";

export function ProviderFundingStatus({ provider }: { provider: string }) {
  const { t } = useI18n();
  const [status, setStatus] = useState<ProviderFundingStatusView | null>(null);
  const [unavailable, setUnavailable] = useState(false);

  useEffect(() => {
    if (provider === "") return;
    let active = true;
    setStatus(null);
    setUnavailable(false);
    coreApi
      .getProviderFundingStatus(provider)
      .then((next) => {
        if (active) setStatus(next);
      })
      .catch(() => {
        if (active) setUnavailable(true);
      });
    return () => {
      active = false;
    };
  }, [provider]);

  if (unavailable) {
    return (
      <section className="settings-provider-funding">
        <h3>{t("settings.funding.title")}</h3>
        <p className="muted">{t("settings.funding.unavailable")}</p>
      </section>
    );
  }
  if (!status) return null;
  const missingEvidence = status.missingEvidence ?? [];

  return (
    <section
      className="settings-provider-funding"
      data-testid="provider-funding-status"
    >
      <div className="section-heading">
        <h3>{t("settings.funding.title")}</h3>
        <Badge tone="neutral">
          {status.scope ?? status.provider ?? provider}
        </Badge>
      </div>
      <p className="muted">{t("settings.funding.hint")}</p>
      <dl className="request-facts">
        <div>
          <dt>{t("settings.funding.provider")}</dt>
          <dd>
            <code>{status.provider ?? provider}</code>
          </dd>
        </div>
        <div>
          <dt>{t("request.funding.providerEvidence")}</dt>
          <dd>{t("request.funding.providerEvidenceMissing")}</dd>
        </div>
        <div>
          <dt>{t("request.funding.guard")}</dt>
          <dd>{t("request.funding.guardNotSatisfied")}</dd>
        </div>
        {status.extraUsage !== undefined && (
          <div>
            <dt>{t("request.funding.extraUsage")}</dt>
            <dd>
              <code>{status.extraUsage}</code>
            </dd>
          </div>
        )}
        {missingEvidence.length > 0 && (
          <div>
            <dt>{t("request.funding.missingEvidence")}</dt>
            <dd>
              <ul className="request-value-list">
                {missingEvidence.map((item) => (
                  <li key={item}>
                    <code>{item}</code>
                  </li>
                ))}
              </ul>
            </dd>
          </div>
        )}
      </dl>
      {status.note && <p className="muted">{status.note}</p>}
    </section>
  );
}
