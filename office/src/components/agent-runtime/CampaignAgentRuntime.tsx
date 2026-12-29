import { useCallback, useEffect, useRef, useState } from "react";
import type {
  AgentHandoffDetailDto,
  AgentHandoffSummaryDto,
  AgentRuntimeStatusDto,
  AgentSupervisionDto,
} from "../../coreApi";
import { CoreApiError, coreApi } from "../../coreApi";
import { formatTimestamp } from "../../format";
import { useI18n } from "../../i18n";
import { AgentRuntimeToolGrants } from "../agent-tools/AgentRuntimeToolGrants";
import { Button } from "../ui/Button";
import { ErrorState, LoadingState } from "../ui/Surface";
import { AgentRuntimeFacts } from "./AgentRuntimeFacts";
import { AgentRuntimeHandoffs, type HandoffBusy } from "./AgentRuntimeHandoffs";
import { AgentRuntimePlanPaths } from "./AgentRuntimePlanPaths";
import { AgentRuntimePolicy } from "./AgentRuntimePolicy";
import { AgentRuntimePreparation } from "./AgentRuntimePreparation";
import { AgentRuntimeSupervision } from "./AgentRuntimeSupervision";
import { AgentRuntimeUsage } from "./AgentRuntimeUsage";

interface RuntimeProjection {
  status: AgentRuntimeStatusDto;
  handoffs: AgentHandoffSummaryDto[];
  supervision: AgentSupervisionDto;
}

interface SectionErrors {
  handoffs: string | null;
  supervision: string | null;
  roles: string | null;
}

const EMPTY_SUPERVISION: AgentSupervisionDto = {
  findings: [],
  proposals: [],
  decisions: [],
};

const EMPTY_ERRORS: SectionErrors = {
  handoffs: null,
  supervision: null,
  roles: null,
};

function errorText(cause: unknown, t: ReturnType<typeof useI18n>["t"]): string {
  if (cause instanceof CoreApiError) {
    return t("agentRuntime.error.typed", {
      status: cause.status,
      code: cause.code ?? "—",
      message: cause.message,
    });
  }
  if (cause instanceof Error && cause.message !== "") return cause.message;
  return t("agentRuntime.error.unknown");
}

export function CampaignAgentRuntime({
  campaignId,
  campaignStatus,
  planRequestId = null,
  attempts = [],
}: {
  campaignId: string;
  campaignStatus: string;
  planRequestId?: string | null;
  attempts?: Array<{ unitId: string; attemptId: string; status: string }>;
}) {
  const { t, locale } = useI18n();
  const [data, setData] = useState<RuntimeProjection | null>(null);
  const [roles, setRoles] = useState<
    Awaited<ReturnType<typeof coreApi.listAgentRoles>>["roles"]
  >([]);
  const [sectionErrors, setSectionErrors] =
    useState<SectionErrors>(EMPTY_ERRORS);
  const [fatalError, setFatalError] = useState<string | null>(null);
  const [stale, setStale] = useState(false);
  const [refreshing, setRefreshing] = useState(false);
  const [lastLoadedAt, setLastLoadedAt] = useState<string | null>(null);
  const [toolRefreshToken, setToolRefreshToken] = useState(0);
  const [offline, setOffline] = useState(
    typeof navigator !== "undefined" && navigator.onLine === false,
  );

  const [prepareConfirming, setPrepareConfirming] = useState(false);
  const [prepareTarget, setPrepareTarget] = useState<string | null>(null);
  const [prepareBusy, setPrepareBusy] = useState(false);
  const [prepareError, setPrepareError] = useState<string | null>(null);
  const [prepareNotice, setPrepareNotice] = useState<string | null>(null);

  const [handoffBusy, setHandoffBusy] = useState<HandoffBusy | null>(null);
  const [handoffError, setHandoffError] = useState<string | null>(null);
  const [handoffNotice, setHandoffNotice] = useState<string | null>(null);
  const [cancelTarget, setCancelTarget] = useState<string | null>(null);
  const [cancelReason, setCancelReason] = useState("");
  const [selectedHandoffId, setSelectedHandoffId] = useState<string | null>(
    null,
  );
  const [handoffDetail, setHandoffDetail] =
    useState<AgentHandoffDetailDto | null>(null);
  const [detailLoading, setDetailLoading] = useState(false);
  const [detailError, setDetailError] = useState<string | null>(null);

  const [decisionTarget, setDecisionTarget] = useState<string | null>(null);
  const [decisionReason, setDecisionReason] = useState("");
  const [decisionBusy, setDecisionBusy] = useState(false);
  const [decisionError, setDecisionError] = useState<string | null>(null);
  const [supervisionNotice, setSupervisionNotice] = useState<string | null>(
    null,
  );

  const mounted = useRef(true);
  const dataRef = useRef<RuntimeProjection | null>(null);
  const requestRef = useRef(0);
  const detailRequestRef = useRef(0);
  const selectedHandoffIdRef = useRef<string | null>(null);

  useEffect(() => {
    dataRef.current = data;
  }, [data]);

  useEffect(() => {
    selectedHandoffIdRef.current = selectedHandoffId;
  }, [selectedHandoffId]);

  // A route-level Campaign change must never carry a confirmation, a selected
  // handoff or a supervision decision into the new Campaign's projection.
  useEffect(() => {
    if (campaignId === "") return;
    requestRef.current += 1;
    detailRequestRef.current += 1;
    dataRef.current = null;
    setData(null);
    setRoles([]);
    setSectionErrors(EMPTY_ERRORS);
    setFatalError(null);
    setStale(false);
    setLastLoadedAt(null);
    setToolRefreshToken(0);
    setPrepareConfirming(false);
    setPrepareTarget(null);
    setPrepareBusy(false);
    setPrepareError(null);
    setPrepareNotice(null);
    setHandoffBusy(null);
    setHandoffError(null);
    setHandoffNotice(null);
    setCancelTarget(null);
    setCancelReason("");
    setSelectedHandoffId(null);
    selectedHandoffIdRef.current = null;
    setHandoffDetail(null);
    setDetailLoading(false);
    setDetailError(null);
    setDecisionTarget(null);
    setDecisionReason("");
    setDecisionBusy(false);
    setDecisionError(null);
    setSupervisionNotice(null);
  }, [campaignId]);

  const fetchHandoffDetail = useCallback(
    async (handoffId: string, clearExisting: boolean) => {
      const request = detailRequestRef.current + 1;
      detailRequestRef.current = request;
      if (clearExisting) {
        setHandoffDetail(null);
        setDetailError(null);
      }
      setDetailLoading(true);
      try {
        const detail = await coreApi.getCampaignAgentHandoff(
          campaignId,
          handoffId,
        );
        if (!mounted.current || request !== detailRequestRef.current) return;
        setHandoffDetail(detail);
      } catch (cause) {
        if (!mounted.current || request !== detailRequestRef.current) return;
        setDetailError(errorText(cause, t));
      } finally {
        if (mounted.current && request === detailRequestRef.current) {
          setDetailLoading(false);
        }
      }
    },
    [campaignId, t],
  );

  const load = useCallback(async () => {
    const request = requestRef.current + 1;
    requestRef.current = request;
    setRefreshing(true);
    const [statusResult, handoffsResult, supervisionResult, rolesResult] =
      await Promise.allSettled([
        coreApi.getCampaignAgentRuntime(campaignId),
        coreApi.listCampaignAgentHandoffs(campaignId),
        coreApi.getCampaignAgentSupervision(campaignId),
        coreApi.listAgentRoles(),
      ]);
    if (!mounted.current || request !== requestRef.current) return;

    const errors: SectionErrors = {
      handoffs:
        handoffsResult.status === "rejected"
          ? errorText(handoffsResult.reason, t)
          : null,
      supervision:
        supervisionResult.status === "rejected"
          ? errorText(supervisionResult.reason, t)
          : null,
      roles:
        rolesResult.status === "rejected"
          ? errorText(rolesResult.reason, t)
          : null,
    };
    setSectionErrors(errors);

    if (statusResult.status === "fulfilled") {
      setData((previous) => ({
        status: statusResult.value,
        handoffs:
          handoffsResult.status === "fulfilled"
            ? handoffsResult.value.handoffs
            : (previous?.handoffs ?? []),
        supervision:
          supervisionResult.status === "fulfilled"
            ? supervisionResult.value
            : (previous?.supervision ?? EMPTY_SUPERVISION),
      }));
      setFatalError(null);
      setStale(errors.handoffs !== null || errors.supervision !== null);
      setLastLoadedAt(new Date().toISOString());
      setToolRefreshToken((current) => current + 1);
    } else if (dataRef.current === null) {
      setFatalError(errorText(statusResult.reason, t));
    } else {
      setStale(true);
    }

    if (rolesResult.status === "fulfilled") {
      setRoles(rolesResult.value.roles);
    }

    const selected = selectedHandoffIdRef.current;
    if (selected !== null) {
      const stillListed =
        handoffsResult.status === "fulfilled" &&
        handoffsResult.value.handoffs.some(
          (handoff) => handoff.handoffId === selected,
        );
      if (handoffsResult.status === "fulfilled" && !stillListed) {
        setSelectedHandoffId(null);
        selectedHandoffIdRef.current = null;
        setHandoffDetail(null);
        setDetailError(null);
      } else if (handoffsResult.status === "fulfilled") {
        await fetchHandoffDetail(selected, false);
      }
    }
    setRefreshing(false);
  }, [campaignId, t, fetchHandoffDetail]);

  useEffect(() => {
    mounted.current = true;
    void load();
    return () => {
      mounted.current = false;
      requestRef.current += 1;
      detailRequestRef.current += 1;
    };
  }, [load]);

  useEffect(() => {
    const online = () => setOffline(false);
    const offlineListener = () => setOffline(true);
    window.addEventListener("online", online);
    window.addEventListener("offline", offlineListener);
    return () => {
      window.removeEventListener("online", online);
      window.removeEventListener("offline", offlineListener);
    };
  }, []);

  async function confirmPrepare() {
    if (prepareTarget === null || prepareTarget !== campaignId) {
      setPrepareConfirming(false);
      setPrepareTarget(null);
      setPrepareError(t("agentRuntime.prepare.staleTarget"));
      return;
    }
    setPrepareBusy(true);
    setPrepareError(null);
    setPrepareNotice(null);
    try {
      await coreApi.prepareCampaignAgentRuntime(prepareTarget);
      setPrepareConfirming(false);
      setPrepareTarget(null);
      setPrepareNotice(t("agentRuntime.prepare.success"));
      await load();
    } catch (cause) {
      setPrepareError(errorText(cause, t));
      await load();
    } finally {
      setPrepareBusy(false);
    }
  }

  async function inspectHandoff(handoffId: string) {
    if (selectedHandoffId === handoffId) {
      setSelectedHandoffId(null);
      setHandoffDetail(null);
      setDetailError(null);
      return;
    }
    setSelectedHandoffId(handoffId);
    await fetchHandoffDetail(handoffId, true);
  }

  async function replayHandoff(handoffId: string) {
    setHandoffBusy({ handoffId, kind: "replay" });
    setHandoffError(null);
    setHandoffNotice(null);
    try {
      await coreApi.replayCampaignAgentHandoff(campaignId, handoffId);
      setHandoffNotice(t("agentRuntime.handoffs.replayed"));
      await load();
    } catch (cause) {
      setHandoffError(errorText(cause, t));
      await load();
    } finally {
      setHandoffBusy(null);
    }
  }

  function requestCancel(handoffId: string) {
    setCancelTarget(handoffId);
    setCancelReason("");
    setHandoffError(null);
    setHandoffNotice(null);
  }

  async function confirmCancel() {
    if (!cancelTarget || cancelReason.trim() === "") return;
    const handoffId = cancelTarget;
    setHandoffBusy({ handoffId, kind: "cancel" });
    setHandoffError(null);
    setHandoffNotice(null);
    try {
      await coreApi.cancelCampaignAgentHandoff(
        campaignId,
        handoffId,
        cancelReason.trim(),
      );
      setCancelTarget(null);
      setCancelReason("");
      setHandoffNotice(t("agentRuntime.handoffs.cancelled"));
      if (selectedHandoffId === handoffId) {
        setSelectedHandoffId(null);
        setHandoffDetail(null);
      }
      await load();
    } catch (cause) {
      setHandoffError(errorText(cause, t));
      await load();
    } finally {
      setHandoffBusy(null);
    }
  }

  function requestDecision(proposalId: string) {
    setDecisionTarget(proposalId);
    setDecisionReason("");
    setDecisionError(null);
    setSupervisionNotice(null);
  }

  async function confirmDecision() {
    if (!decisionTarget || decisionReason.trim() === "") return;
    const proposalId = decisionTarget;
    setDecisionBusy(true);
    setDecisionError(null);
    setSupervisionNotice(null);
    try {
      await coreApi.decideCampaignAgentSupervision(
        campaignId,
        proposalId,
        decisionReason.trim(),
      );
      setDecisionTarget(null);
      setDecisionReason("");
      setSupervisionNotice(t("agentRuntime.supervision.success"));
      await load();
    } catch (cause) {
      setDecisionError(errorText(cause, t));
      await load();
    } finally {
      setDecisionBusy(false);
    }
  }

  if (fatalError && data === null) {
    return (
      <ErrorState
        title={t("agentRuntime.error.title")}
        message={fatalError}
        action={
          <Button onClick={() => void load()}>
            {t("agentRuntime.error.retry")}
          </Button>
        }
      />
    );
  }
  if (data === null) {
    return <LoadingState label={t("agentRuntime.loading")} />;
  }

  const facts = data.status.facts;
  const state = data.status.state;
  const handoffs = data.handoffs;
  let prepareBlockedReason: string | null = null;
  // Pre-implementation preparation stages are retryable: Core's prepare
  // resumes a completed Triage verdict, reuses stable handoff idempotency keys
  // and replays completed model calls, while any later stage may already own
  // a frozen WorkGraph/implementation that must not be re-dispatched.
  const retryablePreparationStage =
    state === null ||
    ["INTAKE", "TRIAGE", "PLANNING", "SPECIFICATION"].includes(state.stage);
  if (campaignStatus !== "AUTHORIZED") {
    prepareBlockedReason = t("agentRuntime.prepare.disabled.status", {
      status: campaignStatus,
    });
  } else if (state !== null && (state.paused || state.hardStop)) {
    prepareBlockedReason = t("agentRuntime.prepare.disabled.stopped", {
      reason:
        state.pauseReason ||
        (state.hardStop
          ? t("agentRuntime.prepare.hardStop")
          : t("agentRuntime.prepare.paused")),
    });
  } else if (!retryablePreparationStage) {
    prepareBlockedReason = t("agentRuntime.prepare.disabled.stage", {
      stage: state?.stage ?? "UNKNOWN",
    });
  }

  return (
    <div className="agent-runtime">
      <div className="agent-runtime-head">
        <div>
          <h2>{t("agentRuntime.title")}</h2>
          <p className="muted">{t("agentRuntime.description")}</p>
        </div>
        <div className="agent-runtime-head-actions">
          <span className="muted">
            {t("agentRuntime.fetched", {
              date: lastLoadedAt ? formatTimestamp(lastLoadedAt, locale) : "—",
            })}
          </span>
          {refreshing && (
            <span className="muted" role="status">
              {t("agentRuntime.refreshing")}
            </span>
          )}
          <Button
            size="sm"
            busy={refreshing}
            disabled={refreshing || prepareBusy}
            onClick={() => void load()}
          >
            {t("agentRuntime.refresh")}
          </Button>
        </div>
      </div>
      {offline && (
        <p className="ui-callout ui-callout--attention" role="status">
          {t("agentRuntime.offline")}
        </p>
      )}
      {stale && (
        <p className="ui-callout ui-callout--danger" role="alert">
          {t("agentRuntime.stale")}{" "}
          <Button size="sm" onClick={() => void load()}>
            {t("agentRuntime.error.retry")}
          </Button>
        </p>
      )}
      {fatalError && data !== null && (
        <p className="ui-callout ui-callout--danger" role="alert">
          {fatalError}
        </p>
      )}

      <AgentRuntimePreparation
        campaignId={campaignId}
        campaignStatus={campaignStatus}
        facts={facts}
        state={state}
        openHandoffCount={data.status.openHandoffCount}
        blockedReason={prepareBlockedReason}
        confirming={prepareConfirming}
        busy={prepareBusy}
        error={prepareError}
        notice={prepareNotice}
        onRequestPrepare={() => {
          setPrepareError(null);
          setPrepareNotice(null);
          setPrepareTarget(campaignId);
          setPrepareConfirming(true);
        }}
        onConfirmPrepare={() => void confirmPrepare()}
        onCancelPrepare={() => {
          setPrepareConfirming(false);
          setPrepareTarget(null);
        }}
      />
      <AgentRuntimeFacts
        facts={facts}
        sessions={data.status.sessions}
        leases={data.status.leases}
        roles={roles}
        rolesError={sectionErrors.roles}
      />
      <AgentRuntimePlanPaths
        key={`${planRequestId ?? "no-plan"}:${toolRefreshToken}`}
        requestId={planRequestId}
      />
      <AgentRuntimeToolGrants
        key={`${campaignId}:${toolRefreshToken}`}
        campaignId={campaignId}
        attempts={attempts}
      />
      <AgentRuntimeHandoffs
        handoffs={handoffs}
        sectionError={sectionErrors.handoffs}
        selectedId={selectedHandoffId}
        detail={handoffDetail}
        detailLoading={detailLoading}
        detailError={detailError}
        busy={handoffBusy}
        error={handoffError}
        notice={handoffNotice}
        cancelTarget={cancelTarget}
        cancelReason={cancelReason}
        onInspect={(handoffId) => void inspectHandoff(handoffId)}
        onReplay={(handoffId) => void replayHandoff(handoffId)}
        onRequestCancel={requestCancel}
        onCancelReason={setCancelReason}
        onConfirmCancel={() => void confirmCancel()}
        onDismissCancel={() => {
          setCancelTarget(null);
          setCancelReason("");
        }}
      />
      <AgentRuntimeSupervision
        supervision={data.supervision}
        sectionError={sectionErrors.supervision}
        decisionTarget={decisionTarget}
        decisionReason={decisionReason}
        decisionBusy={decisionBusy}
        decisionError={decisionError}
        notice={supervisionNotice}
        onRequestDecision={requestDecision}
        onDecisionReason={setDecisionReason}
        onConfirmDecision={() => void confirmDecision()}
        onDismissDecision={() => {
          setDecisionTarget(null);
          setDecisionReason("");
        }}
      />
      <AgentRuntimePolicy policy={data.status.schedulerPolicy} />
      <AgentRuntimeUsage usage={data.status.roleUsage} />
    </div>
  );
}
