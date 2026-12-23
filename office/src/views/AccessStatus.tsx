import { useCallback, useEffect, useState } from "react";
import { Badge, type BadgeTone } from "../components/ui/Badge";
import { Button } from "../components/ui/Button";
import {
  EmptyState,
  ErrorState,
  LoadingState,
  Panel,
} from "../components/ui/Surface";
import {
  type AccessStatus as AccessStatusView,
  CoreApiError,
  coreApi,
} from "../coreApi";
import { useI18n } from "../i18n";

function tailscaleTone(status: string): BadgeTone {
  if (status === "CONNECTED" || status === "CONFIGURED") return "success";
  if (status === "DISCONNECTED") return "attention";
  return "muted";
}

export function AccessStatus() {
  const { t } = useI18n();
  const [access, setAccess] = useState<AccessStatusView | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);

  const refresh = useCallback(async () => {
    try {
      const next = await coreApi.getAccessStatus();
      setAccess(next);
      setError(null);
    } catch (cause) {
      setError(
        cause instanceof CoreApiError ? cause.message : t("access.error.load"),
      );
    } finally {
      setLoading(false);
    }
  }, [t]);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  if (loading) return <LoadingState label={t("access.loading")} />;
  if (!access && error) {
    return (
      <ErrorState
        title={t("common.errorTitle")}
        message={error}
        action={
          <Button onClick={() => void refresh()}>{t("common.retry")}</Button>
        }
      />
    );
  }
  if (!access) {
    return (
      <EmptyState
        title={t("access.error.unknownTitle")}
        description={t("access.error.unknownDescription")}
      />
    );
  }

  return (
    <div className="access-workspace">
      {error && (
        <div className="ui-callout ui-callout--danger" role="alert">
          {error}
        </div>
      )}
      <Panel>
        <div className="section-heading">
          <div>
            <h2>{t("access.local.title")}</h2>
            <p className="muted">{t("access.local.description")}</p>
          </div>
          <div className="row">
            <Badge tone="success">{access.local.status}</Badge>
            <Button size="sm" onClick={() => void refresh()}>
              {t("access.local.refresh")}
            </Button>
          </div>
        </div>
        <p className="muted">{t("access.local.directNote")}</p>
      </Panel>

      <Panel>
        <div className="section-heading">
          <h2>{t("access.remote.title")}</h2>
          <Badge tone={tailscaleTone(access.tailscale.status)}>
            {access.tailscale.status}
          </Badge>
        </div>
        {access.tailscale.status === "CONFIGURED" ? (
          <p className="muted">{t("access.remote.configured")}</p>
        ) : access.tailscale.status === "CONNECTED" ? (
          <p className="muted">{t("access.remote.connected")}</p>
        ) : access.tailscale.status === "DISCONNECTED" ? (
          <p className="muted">{t("access.remote.disconnected")}</p>
        ) : access.tailscale.status === "UNKNOWN" ? (
          <p className="muted">{t("access.remote.unknown")}</p>
        ) : (
          <p className="muted">{t("access.remote.disabled")}</p>
        )}
        {access.tailscale.enabled ? (
          <>
            {access.tailscale.httpsEndpoint ? (
              <p>
                {t("access.remote.endpoint")}{" "}
                <a
                  href={access.tailscale.httpsEndpoint}
                  target="_blank"
                  rel="noreferrer"
                >
                  {access.tailscale.httpsEndpoint}
                </a>
              </p>
            ) : (
              <p className="muted">{t("access.remote.noEndpoint")}</p>
            )}
            {access.tailscale.error && (
              <p className="error">{access.tailscale.error}</p>
            )}
          </>
        ) : (
          <p className="muted">{t("access.remote.localAvailable")}</p>
        )}
        <div className="ui-callout ui-callout--info access-remote-guidance">
          <strong>{t("access.remote.guidanceTitle")}</strong>
          <p>{t("access.remote.guidance")}</p>
        </div>
      </Panel>
      <p className="muted access-refresh">{t("access.refreshNote")}</p>
    </div>
  );
}
