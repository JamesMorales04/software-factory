import { useEffect, useRef, useState } from "react";
import { CoreApiError, coreApi } from "../../coreApi";
import type { CampaignStageTelemetry } from "../../generated/stageTelemetry";
import { useI18n } from "../../i18n";
import { parseCampaignStageTelemetry } from "../../stageTelemetryValidation";
import { Button } from "../ui/Button";
import {
  StageTelemetry,
  type StageTelemetryPanelState,
  StageTelemetryUsage,
} from "./StageTelemetry";

const DEFAULT_POLL_MS = 5_000;

function errorStatus(cause: unknown): number | null {
  if (cause instanceof CoreApiError) return cause.status;
  if (typeof cause === "object" && cause !== null && "status" in cause) {
    const status = (cause as { status: unknown }).status;
    return typeof status === "number" ? status : null;
  }
  return null;
}

function errorMessage(cause: unknown, fallback: string): string {
  return cause instanceof CoreApiError
    ? cause.message
    : cause instanceof Error
      ? cause.message
      : fallback;
}

function isEmptyProjection(data: CampaignStageTelemetry): boolean {
  return data.stages.every((stage) => stage.status === "NO_RUN");
}

export interface CampaignStageTelemetryController {
  state: StageTelemetryPanelState;
  refreshing: boolean;
  refresh: () => void;
}

/**
 * Fetch boundary for the frozen `GET /campaigns/{id}/telemetry` read.
 *
 * A 404 is reported as an explicit unavailable state and stops polling: this
 * UI branch may run against a Core baseline that does not yet include the
 * isolated route patch. No retry button is exposed for a missing operation.
 */
export function useCampaignStageTelemetry(
  campaignId: string,
  pollMs: number = DEFAULT_POLL_MS,
): CampaignStageTelemetryController {
  const { t } = useI18n();
  const [state, setState] = useState<StageTelemetryPanelState>({
    status: "loading",
  });
  const [refreshing, setRefreshing] = useState(false);
  const [reloadToken, setReloadToken] = useState(0);
  const dataRef = useRef<CampaignStageTelemetry | null>(null);
  const terminalRef = useRef(false);
  const inFlightRef = useRef(false);

  useEffect(() => {
    // `reloadToken` is an explicit manual-refresh trigger; read it so the
    // dependency is honest.
    void reloadToken;
    terminalRef.current = false;
    inFlightRef.current = false;
    let active = true;
    let timer: number | null = null;

    async function load() {
      if (!active || terminalRef.current || inFlightRef.current) return;
      inFlightRef.current = true;
      setRefreshing(true);
      try {
        const raw = await coreApi.getCampaignStageTelemetry(campaignId);
        if (!active) return;
        const parsed = parseCampaignStageTelemetry(raw);
        if (!parsed.ok) {
          const message = t("stageTelemetry.invalidPayload", {
            reason: parsed.error,
          });
          if (dataRef.current !== null) {
            setState({ status: "stale", data: dataRef.current, message });
          } else {
            setState({ status: "error", message });
          }
          return;
        }
        const data = parsed.value;
        dataRef.current = data;
        setState(
          isEmptyProjection(data)
            ? { status: "empty", data }
            : { status: "ready", data },
        );
      } catch (cause) {
        if (!active) return;
        if (errorStatus(cause) === 404) {
          terminalRef.current = true;
          if (timer !== null) window.clearInterval(timer);
          setState({
            status: "unavailable",
            message: t("stageTelemetry.unavailableBody"),
          });
          return;
        }
        const message = errorMessage(cause, t("stageTelemetry.errorBody"));
        if (dataRef.current !== null) {
          setState({ status: "stale", data: dataRef.current, message });
        } else {
          setState({ status: "error", message });
        }
      } finally {
        inFlightRef.current = false;
        if (active) setRefreshing(false);
      }
    }

    void load();
    timer = window.setInterval(() => void load(), pollMs);
    return () => {
      active = false;
      if (timer !== null) window.clearInterval(timer);
    };
  }, [campaignId, pollMs, reloadToken, t]);

  return {
    state,
    refreshing,
    refresh: () => {
      if (inFlightRef.current || terminalRef.current) return;
      setReloadToken((value) => value + 1);
    },
  };
}

export function StageTelemetryPanel({
  campaignId,
  pollMs = DEFAULT_POLL_MS,
}: {
  campaignId: string;
  pollMs?: number;
}) {
  const controller = useCampaignStageTelemetry(campaignId, pollMs);
  return (
    <StageTelemetry
      state={controller.state}
      refreshing={controller.refreshing}
      onRefresh={controller.refresh}
    />
  );
}

export function StageTelemetryUsagePanel({
  state,
  refreshing,
  onRefresh,
}: {
  state: StageTelemetryPanelState;
  refreshing: boolean;
  onRefresh: () => void;
}) {
  const { t } = useI18n();
  const data =
    state.status === "ready" || state.status === "stale" ? state.data : null;

  if (state.status === "unavailable") {
    return (
      <p className="ui-callout ui-callout--attention" role="status">
        {state.message}
      </p>
    );
  }

  if (state.status === "loading") {
    return <p className="muted">{t("stageTelemetry.usage.loading")}</p>;
  }

  if (state.status === "error") {
    return (
      <div className="ui-callout ui-callout--danger" role="alert">
        <p>{state.message}</p>
        <Button
          size="sm"
          variant="quiet"
          busy={refreshing}
          disabled={refreshing}
          onClick={onRefresh}
        >
          {t("common.retry")}
        </Button>
      </div>
    );
  }

  if (state.status === "empty") {
    return <p className="muted">{t("stageTelemetry.usage.empty")}</p>;
  }

  if (data === null) {
    return null;
  }

  return (
    <>
      {state.status === "stale" && (
        <p className="ui-callout ui-callout--attention" role="status">
          {t("stageTelemetry.usage.stale", {
            sequence: data.ledgerSequence,
          })}{" "}
          <Button
            size="sm"
            variant="quiet"
            busy={refreshing}
            disabled={refreshing}
            onClick={onRefresh}
          >
            {t("common.retry")}
          </Button>
        </p>
      )}
      <StageTelemetryUsage stages={data.stages} />
    </>
  );
}
