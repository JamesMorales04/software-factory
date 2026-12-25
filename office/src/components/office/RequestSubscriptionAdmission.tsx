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

const MIN_STATEMENT_CHARS = 20;
const ADMISSION_LIFETIME_MS = 24 * 60 * 60 * 1000;

/**
 * Request-scoped Owner subscription admission. For an Owner-controlled provider
 * it first records the durable Extra Usage declaration (when one is not already
 * active) and then records the bounded request admission. Core revalidates the
 * exact route, settings revision and declaration before dispatching a model
 * call; this surface never verifies the upstream provider Console.
 */
export function RequestSubscriptionAdmission({
  requestId,
  provider,
  onRecorded,
}: {
  requestId: string;
  provider: string;
  onRecorded?: () => void;
}) {
  const { t } = useI18n();
  const [checking, setChecking] = useState(true);
  const [extraUsage, setExtraUsage] = useState<ProviderExtraUsageView | null>(
    null,
  );
  const [ownerControlled, setOwnerControlled] = useState(false);
  const [checkError, setCheckError] = useState<string | null>(null);
  const [statement, setStatement] = useState("");
  const [confirmed, setConfirmed] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  const defaultStatement = t("request.funding.action.defaultStatement", {
    provider,
  });

  const check = useCallback(async () => {
    if (provider === "") return;
    setChecking(true);
    setCheckError(null);
    try {
      const next = await coreApi.getProviderExtraUsage(provider);
      setExtraUsage(next);
      setOwnerControlled(true);
    } catch (cause) {
      if (cause instanceof CoreApiError && cause.status === 404) {
        setExtraUsage(null);
        setOwnerControlled(false);
      } else {
        setCheckError(
          errorMessage(cause, t("request.funding.action.loadError")),
        );
      }
    } finally {
      setChecking(false);
    }
  }, [provider, t]);

  useEffect(() => {
    setStatement((current) => current || defaultStatement);
    setError(null);
    setNotice(null);
    setConfirmed(false);
    void check();
  }, [check, defaultStatement]);

  const declarationActive =
    extraUsage?.active === true &&
    extraUsage.declaration !== null &&
    extraUsage.declaration?.revokedAt == null;
  const needsDeclaration = ownerControlled && !declarationActive;

  async function submit(event: React.FormEvent) {
    event.preventDefault();
    setError(null);
    setNotice(null);
    if (!confirmed) {
      setError(t("request.funding.action.confirmRequired"));
      return;
    }
    if (statement.trim().length < MIN_STATEMENT_CHARS) {
      setError(t("request.funding.action.statementRequired"));
      return;
    }
    setBusy(true);
    try {
      let active = declarationActive;
      if (needsDeclaration) {
        const declared = await coreApi.declareProviderExtraUsage(provider, {
          extra_usage_disabled: true,
          statement: statement.trim(),
          idempotency_key: newIdempotencyKey(),
        });
        setExtraUsage(declared);
        active = declared.active === true;
      }
      const now = Date.now();
      await coreApi.createIntakeSubscriptionAdmission(requestId, {
        assumption_id: `owner-ui:${requestId}:${now}`.slice(0, 128),
        confirmed_by: `local-owner:${provider}`.slice(0, 128),
        confirmed_at_ms: now - 5_000,
        valid_until_ms: now + ADMISSION_LIFETIME_MS,
        extra_usage_disabled: active || !needsDeclaration,
        statement: statement.trim(),
        test_profile_id: `${provider}-subscription`,
        idempotency_key: newIdempotencyKey(),
      });
      setConfirmed(false);
      setNotice(t("request.funding.action.success"));
      onRecorded?.();
    } catch (cause) {
      setError(errorMessage(cause, t("request.funding.action.error")));
    } finally {
      setBusy(false);
    }
  }

  return (
    <section
      className="ui-panel request-subscription-admission"
      data-testid="request-subscription-admission"
    >
      <div className="section-heading">
        <h3>{t("request.funding.action.title")}</h3>
        <Badge tone={declarationActive ? "success" : "attention"}>
          {t(
            declarationActive
              ? "request.funding.action.declarationActiveBadge"
              : "request.funding.action.declarationRequiredBadge",
          )}
        </Badge>
      </div>
      <p className="muted">{t("request.funding.action.description")}</p>

      {checking ? (
        <p className="muted" role="status">
          {t("request.funding.action.loading")}
        </p>
      ) : checkError ? (
        <div className="ui-callout ui-callout--danger" role="alert">
          <p>{checkError}</p>
          <Button
            type="button"
            size="sm"
            variant="secondary"
            onClick={() => void check()}
          >
            {t("request.funding.action.retry")}
          </Button>
        </div>
      ) : (
        <>
          <p className="muted" role="status">
            {declarationActive && extraUsage?.declaration
              ? t("request.funding.action.declarationActive", {
                  id: extraUsage.declaration.declarationId,
                })
              : ownerControlled
                ? t("request.funding.action.declarationMissing", { provider })
                : t("request.funding.action.noDeclarationNeeded", {
                    provider,
                  })}
          </p>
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
          <form
            className="settings-form"
            onSubmit={(event) => void submit(event)}
          >
            <Textarea
              label={t("request.funding.action.statementLabel")}
              value={statement}
              onChange={(event) => setStatement(event.target.value)}
              rows={2}
              maxLength={2000}
            />
            <Checkbox
              label={
                needsDeclaration
                  ? t("request.funding.action.confirmExtraUsage")
                  : t("request.funding.action.confirmAdmission")
              }
              checked={confirmed}
              onChange={(event) => setConfirmed(event.target.checked)}
            />
            <div className="row">
              <Button type="submit" variant="primary" disabled={busy}>
                {busy
                  ? t("request.funding.action.submitting")
                  : t("request.funding.action.submit")}
              </Button>
            </div>
          </form>
        </>
      )}
    </section>
  );
}
