import { useCallback, useEffect, useState } from "react";
import {
  CoreApiError,
  coreApi,
  newIdempotencyKey,
  type ProviderExtraUsageView,
} from "../../coreApi";
import { useI18n } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { Badge } from "../ui/Badge";
import { Button } from "../ui/Button";
import { Checkbox, Textarea } from "../ui/Field";
import { Panel } from "../ui/Surface";

const MIN_STATEMENT_CHARS = 20;

/**
 * Owner-level durable Extra Usage declaration for one Owner-controlled
 * provider connection. Core binds the statement to the exact provider, base
 * URL and credential fingerprint; this surface never verifies the upstream
 * provider Console and never stores an approval by itself.
 */
export function ProviderExtraUsagePanel({
  provider,
  providerName,
  providerConfigured = true,
  onChanged,
}: {
  provider: string;
  providerName?: string;
  providerConfigured?: boolean;
  onChanged?: () => Promise<void> | void;
}) {
  const { t, formatDate } = useI18n();
  const [view, setView] = useState<ProviderExtraUsageView | null>(null);
  const [hidden, setHidden] = useState(false);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [statement, setStatement] = useState("");
  const [confirmed, setConfirmed] = useState(false);
  const [busy, setBusy] = useState(false);
  const [confirmRevoke, setConfirmRevoke] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  const defaultStatement = t("settings.extraUsage.defaultStatement", {
    provider: providerName || provider,
  });

  const load = useCallback(async () => {
    setLoading(true);
    setLoadError(null);
    try {
      const next = await coreApi.getProviderExtraUsage(provider);
      setView(next);
      setHidden(false);
      setStatement((current) => current || defaultStatement);
    } catch (cause) {
      if (
        cause instanceof CoreApiError &&
        cause.status === 404 &&
        /unknown provider/i.test(cause.message)
      ) {
        setHidden(true);
        setView(null);
        return;
      }
      // A 404 "record not found" means the provider connection has not been
      // configured yet (the route exists, the settings row does not). Keep the
      // panel visible and re-check when the provider revision changes.
      if (cause instanceof CoreApiError && cause.status === 404) {
        setView(null);
        setHidden(false);
        setLoadError(null);
        return;
      }
      setLoadError(errorMessage(cause, t("settings.extraUsage.loadError")));
    } finally {
      setLoading(false);
    }
  }, [provider, defaultStatement, t]);

  useEffect(() => {
    setStatement("");
    setConfirmed(false);
    setError(null);
    setNotice(null);
    setConfirmRevoke(false);
    void load();
  }, [load]);

  async function save(event: React.FormEvent) {
    event.preventDefault();
    setError(null);
    setNotice(null);
    if (!confirmed) {
      setError(t("settings.extraUsage.confirmRequired"));
      return;
    }
    if (statement.trim().length < MIN_STATEMENT_CHARS) {
      setError(t("settings.extraUsage.statementRequired"));
      return;
    }
    setBusy(true);
    try {
      const next = await coreApi.declareProviderExtraUsage(provider, {
        extra_usage_disabled: true,
        statement: statement.trim(),
        idempotency_key: newIdempotencyKey(),
      });
      setView(next);
      setConfirmed(false);
      setNotice(t("settings.extraUsage.saved"));
      await onChanged?.();
    } catch (cause) {
      setError(errorMessage(cause, t("settings.extraUsage.actionError")));
    } finally {
      setBusy(false);
    }
  }

  async function revoke() {
    setBusy(true);
    setError(null);
    setNotice(null);
    try {
      const next = await coreApi.revokeProviderExtraUsage(provider);
      setView(next);
      setConfirmRevoke(false);
      setNotice(t("settings.extraUsage.revokedNotice"));
      await onChanged?.();
    } catch (cause) {
      setError(errorMessage(cause, t("settings.extraUsage.actionError")));
    } finally {
      setBusy(false);
    }
  }

  if (hidden) return null;
  if (loading && view === null && loadError === null) {
    return (
      <section className="settings-provider-extra-usage" aria-busy="true">
        <p className="muted">{t("settings.extraUsage.loading")}</p>
      </section>
    );
  }
  if (loadError !== null) {
    return (
      <Panel className="settings-provider-extra-usage">
        <h3>{t("settings.extraUsage.title")}</h3>
        <div className="ui-callout ui-callout--danger" role="alert">
          <p>{loadError}</p>
        </div>
        <Button size="sm" variant="secondary" onClick={() => void load()}>
          {t("settings.extraUsage.retry")}
        </Button>
      </Panel>
    );
  }

  const active = view?.active === true && view.declaration?.revokedAt == null;
  const declaration = view?.declaration ?? null;
  if (!providerConfigured && !active) {
    return (
      <section
        className="settings-provider-extra-usage"
        data-testid={`provider-extra-usage-${provider}`}
      >
        <h3>{t("settings.extraUsage.title")}</h3>
        <p className="muted">
          {t("settings.extraUsage.configureFirst", {
            provider: providerName || provider,
          })}
        </p>
      </section>
    );
  }

  return (
    <Panel
      className="settings-provider-extra-usage"
      data-testid={`provider-extra-usage-${provider}`}
    >
      <div className="section-heading">
        <h3>{t("settings.extraUsage.title")}</h3>
        <Badge tone={active ? "success" : "attention"}>
          {t(
            active
              ? "settings.extraUsage.active"
              : "settings.extraUsage.revoked",
          )}
        </Badge>
      </div>
      <p className="muted">{t("settings.extraUsage.description")}</p>

      {!active && (
        <p className="muted" role="status">
          {t("settings.extraUsage.none")}
        </p>
      )}

      {declaration && (
        <dl className="overview-facts">
          <div>
            <dt>{t("settings.extraUsage.declaration")}</dt>
            <dd>
              <code>{declaration.declarationId}</code>
            </dd>
          </div>
          <div>
            <dt>{t("settings.extraUsage.declaredBy")}</dt>
            <dd>
              <code>{declaration.declaredBy}</code>
            </dd>
          </div>
          <div>
            <dt>{t("settings.extraUsage.declaredAt")}</dt>
            <dd>{formatDate(declaration.declaredAt)}</dd>
          </div>
          <div>
            <dt>{t("settings.extraUsage.statement")}</dt>
            <dd>{declaration.statement}</dd>
          </div>
        </dl>
      )}

      {error && (
        <p className="ui-callout ui-callout--danger" role="alert">
          {error}
        </p>
      )}
      {notice && (
        <p className="notice" role="status">
          {notice}
        </p>
      )}

      {active ? (
        confirmRevoke ? (
          <div className="ui-callout ui-callout--danger" role="alert">
            <p>{t("settings.extraUsage.revokeConfirm")}</p>
            <div className="row">
              <Button
                type="button"
                size="sm"
                variant="danger"
                disabled={busy}
                onClick={() => void revoke()}
              >
                {busy
                  ? t("settings.extraUsage.revoking")
                  : t("settings.extraUsage.confirmRevoke")}
              </Button>
              <Button
                type="button"
                size="sm"
                disabled={busy}
                onClick={() => setConfirmRevoke(false)}
              >
                {t("settings.extraUsage.keep")}
              </Button>
            </div>
          </div>
        ) : (
          <Button
            type="button"
            size="sm"
            variant="secondary"
            disabled={busy}
            onClick={() => setConfirmRevoke(true)}
          >
            {t("settings.extraUsage.revoke")}
          </Button>
        )
      ) : (
        <form className="settings-form" onSubmit={(event) => void save(event)}>
          <Textarea
            label={t("settings.extraUsage.statementLabel")}
            value={statement}
            onChange={(event) => setStatement(event.target.value)}
            rows={3}
            maxLength={2000}
            help={t("settings.extraUsage.statementHelp")}
          />
          <Checkbox
            label={t("settings.extraUsage.confirmLabel")}
            checked={confirmed}
            onChange={(event) => setConfirmed(event.target.checked)}
          />
          <div className="row">
            <Button type="submit" variant="primary" disabled={busy}>
              {busy
                ? t("settings.extraUsage.saving")
                : t("settings.extraUsage.save")}
            </Button>
          </div>
        </form>
      )}
    </Panel>
  );
}
