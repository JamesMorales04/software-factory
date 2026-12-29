import { useCallback, useEffect, useRef, useState } from "react";
import { Link, useParams, useSearchParams } from "react-router-dom";
import { CancelCampaign } from "../CancelCampaign";
import { CampaignAgentRuntime } from "../components/agent-runtime/CampaignAgentRuntime";
import { CampaignDelivery } from "../components/office/CampaignDelivery";
import { CampaignProgressHolds } from "../components/office/CampaignProgressHolds";
import { CampaignPulse } from "../components/office/CampaignPulse";
import { CandidateDiff } from "../components/office/CandidateDiff";
import {
  CandidateFinalSourceBadge,
  CandidateIdentity,
  QualityGatePanel,
  ReceiptEvidenceTable,
  ReceiptModelProvenance,
  ReviewFindings,
} from "../components/office/CandidateEvidence";
import { CandidatePullRequest } from "../components/office/CandidatePullRequest";
import { CheapOpsPanel } from "../components/office/CheapOpsPanel";
import { LinkedIssues } from "../components/office/LinkedIssues";
import { ParticipantSessionList } from "../components/office/ParticipantSessionList";
import { StageTelemetry } from "../components/office/StageTelemetry";
import { useCampaignStageTelemetry } from "../components/office/StageTelemetryPanel";
import { StatusBadge } from "../components/office/StatusBadge";
import { WorkGraphPanel } from "../components/office/WorkGraph";
import { Button, buttonClass } from "../components/ui/Button";
import {
  EmptyState,
  ErrorState,
  LoadingState,
  PageHeader,
  Panel,
} from "../components/ui/Surface";
import { type TabItem, Tabs } from "../components/ui/Tabs";
import {
  type Action,
  type Campaign,
  type CampaignDetail as CampaignDetailData,
  type CampaignProgress,
  CoreApiError,
  coreApi,
  type Gate,
  type LeadRequestProjection,
  type Project,
  type ProviderSession,
  type QualityReceipt,
} from "../coreApi";
import { formatCostMicros, formatTimestamp, shortId } from "../format";
import { useCorePolling } from "../hooks/useCorePolling";
import { useTabParam } from "../hooks/useTabParam";
import { useI18n } from "../i18n";
import { projectDisplayName } from "../workspace";
import { CampaignBudgetPanel } from "./campaign/CampaignBudgetPanel";
import { CampaignEventsPanel } from "./campaign/CampaignEventsPanel";
import {
  countStatuses,
  executionModeLabel,
  summarizeCounts,
  summarizeGates,
  summarizeReceipts,
  CAMPAIGN_TAB_IDS as TAB_IDS,
  type CampaignTabId as TabId,
  TabPanel,
} from "./campaign/campaignTabs";
import { EnvironmentPanel } from "./EnvironmentPanel";

interface LoadedCampaign {
  detail: CampaignDetailData;
  gates: Record<string, Gate | null>;
  receipts: Record<string, QualityReceipt[]>;
  sessions: ProviderSession[];
  action: Action | null;
  project: Project | null;
  lead: LeadRequestProjection | null;
  progress: CampaignProgress | null;
  progressError: boolean;
}

export function CampaignDetail() {
  const { t, locale, formatNumber } = useI18n();
  const { campaignId = "" } = useParams();
  const [searchParams, setSearchParams] = useSearchParams();
  const [tab, selectTab] = useTabParam<TabId>(TAB_IDS, "overview");
  const selectedUnitId = searchParams.get("unit");
  const [loaded, setLoaded] = useState<LoadedCampaign | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [lastLoadedAt, setLastLoadedAt] = useState<string | null>(null);
  const alive = useRef(true);
  const stageTelemetry = useCampaignStageTelemetry(campaignId);

  const selectUnit = (unitId: string | null) => {
    const params = new URLSearchParams(searchParams);
    params.set("tab", "workgraph");
    if (unitId) params.set("unit", unitId);
    else params.delete("unit");
    setSearchParams(params);
  };

  const load = useCallback(async () => {
    const detail = await coreApi.getCampaignDetail(campaignId);
    const progressRequest = coreApi
      .getCampaignProgress(campaignId)
      .then((progress) => ({ progress, progressError: false }))
      .catch(() => ({ progress: null, progressError: true }));
    const [
      actions,
      projects,
      leadRequests,
      allSessions,
      candidateData,
      progressResult,
    ] = await Promise.all([
      coreApi.listActions(),
      coreApi.listProjects(),
      coreApi.listLeadRequests(),
      coreApi.listProviderSessions(),
      Promise.all(
        detail.candidates.map(async (candidate) => {
          const [gate, receipts] = await Promise.all([
            coreApi.getGate(candidate.id),
            coreApi.getCandidateReceipts(candidate.id),
          ]);
          return { candidateId: candidate.id, gate, receipts };
        }),
      ),
      progressRequest,
    ]);
    const action =
      actions.find((item) => item.id === detail.campaign.action_id) ?? null;
    const project = action
      ? (projects.find((item) => item.id === action.project_id) ?? null)
      : null;
    const leadRecord =
      leadRequests.find((item) => item.campaign_id === campaignId) ?? null;
    const lead = leadRecord
      ? await coreApi.getLeadRequest(leadRecord.id)
      : null;
    const attemptIds = new Set(detail.attempts.map((attempt) => attempt.id));
    const sessions = allSessions.filter((session) =>
      attemptIds.has(session.attempt_id),
    );
    const gates: Record<string, Gate | null> = {};
    const receipts: Record<string, QualityReceipt[]> = {};
    for (const item of candidateData) {
      gates[item.candidateId] = item.gate;
      receipts[item.candidateId] = item.receipts;
    }
    if (alive.current) {
      setLoaded({
        detail,
        gates,
        receipts,
        sessions,
        action,
        project,
        lead,
        progress: progressResult.progress,
        progressError: progressResult.progressError,
      });
      setLastLoadedAt(new Date().toISOString());
      setError(null);
    }
  }, [campaignId]);

  useEffect(() => {
    if (campaignId === "") return;
    setLoaded(null);
    setError(null);
    setNotice(null);
    setLastLoadedAt(null);
  }, [campaignId]);

  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);

  const refreshCampaign = useCallback(async () => {
    try {
      await load();
    } catch (cause) {
      if (alive.current) {
        setError(
          cause instanceof CoreApiError
            ? cause.message
            : t("campaignDetail.error.load"),
        );
      }
      throw cause;
    }
  }, [load, t]);

  useCorePolling(refreshCampaign, {
    intervalMs: 5000,
    enabled: campaignId !== "",
    resetKey: campaignId,
  });

  async function handleCancelled(campaign: Campaign) {
    setNotice(
      t("campaignDetail.notice.cancelled", {
        id: shortId(campaign.id),
        status: campaign.status,
      }),
    );
    try {
      await load();
    } catch (cause) {
      setError(
        cause instanceof CoreApiError
          ? cause.message
          : t("campaignDetail.error.refresh"),
      );
    }
  }

  if (error && !loaded) {
    return (
      <ErrorState
        message={error}
        action={
          <Button onClick={() => void refreshCampaign().catch(() => undefined)}>
            {t("common.retry")}
          </Button>
        }
      />
    );
  }
  if (!loaded || loaded.detail.campaign.id !== campaignId) {
    return <LoadingState label={t("campaignDetail.loading")} />;
  }

  const {
    detail,
    gates,
    receipts,
    sessions,
    action,
    project,
    lead,
    progress,
    progressError,
  } = loaded;
  const campaign = detail.campaign;
  const authorization = detail.authorization;
  const candidateIds = detail.candidates.map((candidate) => candidate.id);
  const taskCounts = countStatuses(detail.tasks);
  const runCounts = countStatuses(detail.runs);
  const attemptCounts = countStatuses(detail.attempts);
  const leadBlocked =
    lead?.request.state === "BLOCKED" && lead.request.failure_reason !== null;
  const leadFailed = lead?.request.state === "FAILED";
  const unresolvedSessions = sessions.filter((session) =>
    ["INTENT", "ACTIVE", "CANCEL_REQUESTED", "ORPHANED"].includes(
      session.state,
    ),
  );
  const unconfirmedTermination = sessions.filter(
    (session) =>
      session.state === "CANCEL_REQUESTED" && !session.cleanup_receipt,
  );
  const measuredSessions = sessions.filter((session) => session.usage_known);
  const unmeasuredSessions = sessions.filter((session) => !session.usage_known);
  const totalInput = measuredSessions.reduce(
    (sum, session) => sum + session.input_tokens,
    0,
  );
  const totalOutput = measuredSessions.reduce(
    (sum, session) => sum + session.output_tokens,
    0,
  );
  const turnRecords = sessions.filter(
    (session) => session.turn_id !== "",
  ).length;

  const latestRun = detail.runs.at(-1) ?? null;
  const latestAttempt = detail.attempts.at(-1) ?? null;
  const latestCandidate = detail.candidates.at(-1) ?? null;
  const latestGate = latestCandidate
    ? (gates[latestCandidate.id] ?? null)
    : null;
  const pendingGates = candidateIds.filter((id) => !gates[id]).length;
  const attention: string[] = [];
  if (campaign.status === "BLOCKED_AUTHORIZATION") {
    attention.push(t("campaignDetail.attention.authorization"));
  }
  if (leadBlocked) attention.push(t("campaignDetail.attention.leadBlocked"));
  if (leadFailed) attention.push(t("campaignDetail.attention.leadFailed"));
  if (detail.runs.some((run) => ["FAILED", "REJECTED"].includes(run.status))) {
    attention.push(t("campaignDetail.attention.runFailed"));
  }
  if (
    candidateIds.some((id) =>
      ["REPAIR_REQUIRED", "BLOCKED", "HUMAN_REQUIRED", "NOT_TESTED"].includes(
        gates[id]?.outcome ?? "",
      ),
    )
  ) {
    attention.push(t("campaignDetail.attention.gateReview"));
  }
  if (unresolvedSessions.length > 0) {
    attention.push(t("campaignDetail.attention.sessionCleanup"));
  }
  if (unconfirmedTermination.length > 0) {
    attention.push(t("campaignDetail.attention.termination"));
  }
  const openProgressHolds = progress?.openHolds.length ?? 0;
  if (openProgressHolds > 0) {
    attention.push(
      openProgressHolds === 1
        ? t("campaignDetail.attention.progressHoldOne")
        : t("campaignDetail.attention.progressHold", {
            count: openProgressHolds,
          }),
    );
  }

  const workflow = [
    {
      stage: t("campaignDetail.workflow.stage.project"),
      reference: project
        ? shortId(project.id)
        : t("campaignDetail.workflow.notLinked"),
      state: project
        ? project.repository
        : t("campaignDetail.workflow.projectMissing"),
    },
    {
      stage: t("campaignDetail.workflow.stage.action"),
      reference: action
        ? shortId(action.id)
        : t("campaignDetail.workflow.notFound"),
      state: action
        ? t("campaignDetail.workflow.actionState", {
            status: action.status,
            risk: action.risk,
          })
        : t("campaignDetail.workflow.actionMissing"),
    },
    {
      stage: t("campaignDetail.workflow.stage.lead"),
      reference: lead
        ? shortId(lead.request.id)
        : t("campaignDetail.workflow.notLinked"),
      state: lead
        ? lead.request.state
        : t("campaignDetail.workflow.leadMissing"),
    },
    {
      stage: t("campaignDetail.workflow.stage.assessment"),
      reference: lead?.assessment
        ? shortId(lead.assessment.id)
        : t("campaignDetail.workflow.missing"),
      state: lead?.assessment
        ? t("campaignDetail.workflow.assessmentState", {
            mechanism: lead.assessment.mechanism,
            date: formatTimestamp(lead.assessment.created_at, locale),
          })
        : t("campaignDetail.workflow.assessmentMissing"),
    },
    {
      stage: t("campaignDetail.workflow.stage.plan"),
      reference: lead?.plan
        ? shortId(lead.plan.plan_hash, 12)
        : t("campaignDetail.workflow.notFrozen"),
      state: lead?.plan
        ? t("campaignDetail.workflow.planState", {
            hash: shortId(lead.plan.config_hash, 12),
          })
        : t("campaignDetail.workflow.planMissing"),
    },
    {
      stage: t("campaignDetail.workflow.stage.campaign"),
      reference: shortId(campaign.id),
      state: campaign.status,
    },
    {
      stage: t("campaignDetail.workflow.stage.workgraph"),
      reference:
        detail.tasks.length === 1
          ? t("campaignDetail.workflow.unitOne", {
              count: detail.tasks.length,
            })
          : t("campaignDetail.workflow.units", {
              count: detail.tasks.length,
            }),
      state: summarizeCounts(taskCounts, t),
    },
    {
      stage: t("campaignDetail.workflow.stage.runs"),
      reference: `${detail.runs.length}`,
      state: summarizeCounts(runCounts, t),
    },
    {
      stage: t("campaignDetail.workflow.stage.attempts"),
      reference: `${detail.attempts.length}`,
      state: summarizeCounts(attemptCounts, t),
    },
    {
      stage: t("campaignDetail.workflow.stage.candidates"),
      reference: `${detail.candidates.length}`,
      state:
        detail.candidates.length === 0
          ? t("campaignDetail.workflow.noneRecorded")
          : pendingGates === 1
            ? t("campaignDetail.workflow.gatePendingOne", {
                count: pendingGates,
              })
            : t("campaignDetail.workflow.gatesPending", {
                count: pendingGates,
              }),
    },
    {
      stage: t("campaignDetail.workflow.stage.verifier"),
      reference: summarizeReceipts(candidateIds, receipts, "verifier", t),
      state: t("campaignDetail.workflow.verifierState"),
    },
    {
      stage: t("campaignDetail.workflow.stage.reviewer"),
      reference: summarizeReceipts(candidateIds, receipts, "reviewer", t),
      state: t("campaignDetail.workflow.reviewerState"),
    },
    {
      stage: t("campaignDetail.workflow.stage.gate"),
      reference: summarizeGates(candidateIds, gates, t),
      state: t("campaignDetail.workflow.gateState"),
    },
  ];

  const tabs: TabItem[] = [
    { id: "overview", label: t("campaignDetail.tabs.overview") },
    {
      id: "workgraph",
      label: t("campaignDetail.tabs.workgraph"),
      count: detail.tasks.length,
    },
    {
      id: "execution",
      label: t("campaignDetail.tabs.execution"),
      count: detail.runs.length + detail.attempts.length,
    },
    {
      id: "candidates",
      label: t("campaignDetail.tabs.candidates"),
      count: detail.candidates.length,
    },
    {
      id: "evidence",
      label: t("campaignDetail.tabs.evidence"),
      count: candidateIds.reduce(
        (sum, id) => sum + (receipts[id]?.length ?? 0),
        0,
      ),
    },
    {
      id: "gate",
      label: t("campaignDetail.tabs.gate"),
      count: candidateIds.filter((id) => gates[id]).length,
    },
    {
      id: "agentRuntime",
      label: t("campaignDetail.tabs.agentRuntime"),
    },
    { id: "budget", label: t("campaignDetail.tabs.budget") },
    {
      id: "events",
      label: t("campaignDetail.tabs.events"),
      count: detail.events.length,
    },
  ];

  return (
    <div className="campaign-workspace">
      <PageHeader
        title={
          action?.objective ??
          t("campaignDetail.title", { id: shortId(campaign.id) })
        }
        description={t("campaignDetail.subtitleSimplified")}
        meta={
          <>
            <StatusBadge
              status={campaign.effective_status ?? campaign.status}
            />
            <span>
              {authorization
                ? executionModeLabel(authorization.executionMode, t)
                : t("campaignDetail.meta.authorizationMissing")}
            </span>
            <span>
              {t("campaignDetail.meta.latestGate")}{" "}
              {latestGate ? (
                <StatusBadge status={latestGate.outcome} />
              ) : (
                t("campaignDetail.pending")
              )}
            </span>
            <span>
              {t("campaignDetail.meta.fetched", {
                date: lastLoadedAt
                  ? formatTimestamp(lastLoadedAt, locale)
                  : "—",
              })}
            </span>
          </>
        }
        actions={
          <>
            <CancelCampaign campaign={campaign} onCancelled={handleCancelled} />
            <Link className={buttonClass("quiet", "sm")} to="/campaigns">
              {t("campaignDetail.back")}
            </Link>
          </>
        }
      />
      {error && (
        <div className="ui-callout ui-callout--danger" role="alert">
          {error} {t("campaignDetail.error.stale")}
        </div>
      )}
      {notice && <p className="notice">{notice}</p>}

      <LinkedIssues
        links={detail.linked_issues}
        onRetried={() => void load()}
      />

      <div className="campaign-detail-layout">
        <div className="campaign-detail-main">
          <Panel className="campaign-summary">
            <div className="campaign-summary-head">
              <h2>{t("campaignDetail.summary.title")}</h2>
              {attention.length === 0 ? (
                <span className="muted">
                  {t("campaignDetail.summary.noAttention")}
                </span>
              ) : (
                <StatusBadge
                  status="HUMAN_REQUIRED"
                  label={
                    attention.length === 1
                      ? t("campaignDetail.summary.attentionOne", {
                          count: attention.length,
                        })
                      : t("campaignDetail.summary.attention", {
                          count: attention.length,
                        })
                  }
                />
              )}
            </div>
            <dl className="overview-facts">
              <div>
                <dt>{t("campaignDetail.summary.project")}</dt>
                <dd>
                  {project ? (
                    <Link to={`/projects/${project.id}`}>
                      {projectDisplayName(project)}
                    </Link>
                  ) : (
                    t("campaignDetail.workflow.notLinked")
                  )}
                </dd>
              </div>
              <div>
                <dt>{t("campaignDetail.summary.frozenPlan")}</dt>
                <dd>
                  {lead?.plan ? (
                    <StatusBadge
                      status="COMPLETED"
                      label={t("campaignDetail.summary.frozen")}
                    />
                  ) : (
                    t("campaignDetail.summary.notRecorded")
                  )}
                </dd>
              </div>
              <div>
                <dt>{t("campaignDetail.summary.authorization")}</dt>
                <dd>
                  {authorization
                    ? authorization.riskClass
                    : t("campaignDetail.summary.notRecorded")}
                </dd>
              </div>
              <div>
                <dt>{t("campaignDetail.summary.latestRun")}</dt>
                <dd>
                  {latestRun ? (
                    <StatusBadge status={latestRun.status} />
                  ) : (
                    t("campaignDetail.summary.none")
                  )}
                </dd>
              </div>
              <div>
                <dt>{t("campaignDetail.summary.latestAttempt")}</dt>
                <dd>
                  {latestAttempt ? (
                    <StatusBadge status={latestAttempt.status} />
                  ) : (
                    t("campaignDetail.summary.none")
                  )}
                </dd>
              </div>
              <div>
                <dt>{t("campaignDetail.summary.latestCandidate")}</dt>
                <dd>
                  {latestCandidate ? (
                    <StatusBadge
                      status="CANDIDATE_READY"
                      label={t("campaignDetail.summary.candidateReady")}
                    />
                  ) : (
                    t("campaignDetail.summary.none")
                  )}
                </dd>
              </div>
              <div>
                <dt>{t("campaignDetail.summary.latestGate")}</dt>
                <dd>
                  {latestGate ? (
                    <StatusBadge status={latestGate.outcome} />
                  ) : (
                    t("campaignDetail.pending")
                  )}
                </dd>
              </div>
            </dl>
            {attention.length > 0 && (
              <div className="ui-callout ui-callout--attention" role="status">
                <ul className="attention-list">
                  {attention.map((reason) => (
                    <li key={reason}>{reason}</li>
                  ))}
                </ul>
              </div>
            )}
          </Panel>

          <Tabs
            items={tabs}
            value={tab}
            onChange={selectTab}
            label={t("campaignDetail.tabs.label")}
          />

          {tab === "overview" && (
            <TabPanel id="overview">
              <Panel>
                <div className="section-heading">
                  <h2>{t("campaignDetail.overview.lifecycleTitle")}</h2>
                  <span className="muted">
                    {t("campaignDetail.overview.lifecycleHint")}
                  </span>
                </div>
                <div className="table-responsive">
                  <table data-testid="workflow-projection">
                    <thead>
                      <tr>
                        <th>{t("campaignDetail.overview.stage")}</th>
                        <th>{t("campaignDetail.overview.reference")}</th>
                        <th>{t("campaignDetail.overview.coreState")}</th>
                      </tr>
                    </thead>
                    <tbody>
                      {workflow.map((row) => (
                        <tr key={row.stage}>
                          <th scope="row">{row.stage}</th>
                          <td
                            data-label={t("campaignDetail.overview.reference")}
                          >
                            {row.reference}
                          </td>
                          <td
                            data-label={t("campaignDetail.overview.coreState")}
                          >
                            {row.state}
                          </td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
                {lead && lead.model_calls.length > 0 && (
                  <div data-testid="lead-model-call-provenance">
                    <h3>{t("campaignDetail.overview.leadModelCalls")}</h3>
                    <p className="muted">
                      {lead.model_calls
                        .map((call) =>
                          t("campaignDetail.overview.leadModelCall", {
                            route: `${call.provider}/${call.model}`,
                            reservation: shortId(call.reservation_id),
                            state: call.state,
                            usage: call.usage_known
                              ? t("campaignDetail.overview.callUsage", {
                                  input: formatNumber(call.input_tokens),
                                  output: formatNumber(call.output_tokens),
                                  total: formatNumber(call.total_tokens),
                                  cost: formatCostMicros(
                                    call.cost_micros,
                                    locale,
                                  ),
                                })
                              : t("campaignDetail.overview.usageUnmeasured"),
                          }),
                        )
                        .join(" · ")}
                    </p>
                  </div>
                )}
              </Panel>
              <CampaignProgressHolds
                key={campaignId}
                campaignId={campaign.id}
                progress={progress}
                error={progressError ? t("campaignProgress.error.load") : null}
                onResolved={load}
              />
              <EnvironmentPanel
                environment={detail.environment ?? null}
                requestId={detail.environment?.plan?.requestId}
                executionBound
              />
            </TabPanel>
          )}

          {tab === "workgraph" && (
            <TabPanel id="workgraph">
              <Panel>
                <div className="section-heading">
                  <h2>
                    {detail.tasks.length === 1
                      ? t("campaignDetail.workgraph.titleOne", {
                          count: detail.tasks.length,
                        })
                      : t("campaignDetail.workgraph.title", {
                          count: detail.tasks.length,
                        })}
                  </h2>
                  <span className="muted">
                    {summarizeCounts(taskCounts, t)}
                  </span>
                </div>
                <WorkGraphPanel
                  tasks={detail.tasks}
                  campaignId={campaign.id}
                  selectedUnitId={selectedUnitId}
                  onSelectUnit={selectUnit}
                  sessions={sessions}
                  gates={gates}
                  receipts={receipts}
                  stale={Boolean(error)}
                  selectedUnitMissing={
                    Boolean(selectedUnitId) &&
                    !detail.tasks.some(
                      (task) => task.unit_id === selectedUnitId,
                    )
                  }
                />
              </Panel>
            </TabPanel>
          )}

          {tab === "execution" && (
            <TabPanel id="execution">
              <StageTelemetry
                state={stageTelemetry.state}
                refreshing={stageTelemetry.refreshing}
                onRefresh={stageTelemetry.refresh}
              />
              <Panel>
                <div className="section-heading">
                  <h2>{t("campaignDetail.execution.title")}</h2>
                  <span className="muted">
                    {summarizeCounts(runCounts, t)} ·{" "}
                    {summarizeCounts(attemptCounts, t)}
                  </span>
                </div>
                {detail.runs.length === 0 ? (
                  <EmptyState
                    title={t("campaignDetail.execution.noRunsTitle")}
                    description={t(
                      "campaignDetail.execution.noRunsDescription",
                    )}
                  />
                ) : (
                  <>
                    <div className="table-responsive">
                      <table>
                        <thead>
                          <tr>
                            <th>{t("campaignDetail.execution.table.run")}</th>
                            <th>
                              {t("campaignDetail.execution.table.status")}
                            </th>
                            <th>
                              {t("campaignDetail.execution.table.attempts")}
                            </th>
                          </tr>
                        </thead>
                        <tbody>
                          {detail.runs.map((run) => (
                            <tr key={run.id}>
                              <td
                                data-label={t(
                                  "campaignDetail.execution.table.run",
                                )}
                              >
                                <code>{shortId(run.id)}</code>
                              </td>
                              <td
                                data-label={t(
                                  "campaignDetail.execution.table.status",
                                )}
                              >
                                <StatusBadge status={run.status} />
                              </td>
                              <td
                                data-label={t(
                                  "campaignDetail.execution.table.attempts",
                                )}
                              >
                                {detail.attempts
                                  .filter(
                                    (attempt) => attempt.run_id === run.id,
                                  )
                                  .map(
                                    (attempt) =>
                                      `${shortId(attempt.id)}:${attempt.status}`,
                                  )
                                  .join(", ") || "—"}
                              </td>
                            </tr>
                          ))}
                        </tbody>
                      </table>
                    </div>
                    <h3>
                      {t("campaignDetail.execution.attemptsTitle", {
                        count: detail.attempts.length,
                      })}
                    </h3>
                    {detail.attempts.length === 0 ? (
                      <p className="muted">
                        {t("campaignDetail.execution.noAttempts")}
                      </p>
                    ) : (
                      <div className="table-responsive">
                        <table>
                          <thead>
                            <tr>
                              <th>
                                {t("campaignDetail.execution.table.attempt")}
                              </th>
                              <th>{t("campaignDetail.execution.table.run")}</th>
                              <th>
                                {t("campaignDetail.execution.table.status")}
                              </th>
                              <th>
                                {t("campaignDetail.execution.table.created")}
                              </th>
                            </tr>
                          </thead>
                          <tbody>
                            {detail.attempts.map((attempt) => (
                              <tr key={attempt.id}>
                                <td
                                  data-label={t(
                                    "campaignDetail.execution.table.attempt",
                                  )}
                                >
                                  <code>{shortId(attempt.id)}</code>
                                </td>
                                <td
                                  data-label={t(
                                    "campaignDetail.execution.table.run",
                                  )}
                                >
                                  <code>{shortId(attempt.run_id)}</code>
                                </td>
                                <td
                                  data-label={t(
                                    "campaignDetail.execution.table.status",
                                  )}
                                >
                                  <StatusBadge status={attempt.status} />
                                </td>
                                <td
                                  className="muted"
                                  data-label={t(
                                    "campaignDetail.execution.table.created",
                                  )}
                                >
                                  {formatTimestamp(attempt.created_at, locale)}
                                </td>
                              </tr>
                            ))}
                          </tbody>
                        </table>
                      </div>
                    )}
                  </>
                )}
              </Panel>
              <Panel>
                <div className="section-heading">
                  <h2>{t("campaignDetail.execution.sessionsTitle")}</h2>
                  <span className="muted">
                    {t("campaignDetail.execution.sessionsHint")}
                  </span>
                </div>
                <ParticipantSessionList
                  sessions={sessions}
                  emptyTitle={t("campaignDetail.execution.sessionsEmptyTitle")}
                  emptyDescription={t(
                    "campaignDetail.execution.sessionsEmptyDescription",
                  )}
                />
              </Panel>
            </TabPanel>
          )}

          {tab === "candidates" && (
            <TabPanel id="candidates">
              {detail.candidates.length === 0 ? (
                <EmptyState
                  title={t("campaignDetail.candidates.emptyTitle")}
                  description={t("campaignDetail.candidates.emptyDescription")}
                />
              ) : (
                detail.candidates.map((candidate) => {
                  const gate = gates[candidate.id] ?? null;
                  return (
                    <Panel key={candidate.id} data-testid="candidate-panel">
                      <div className="session-card-head">
                        <h2>
                          {t("campaignDetail.candidateHeading", {
                            id: shortId(candidate.id),
                          })}
                        </h2>
                        {gate ? (
                          <StatusBadge status={gate.outcome} />
                        ) : (
                          <StatusBadge
                            status="PENDING"
                            label={t("campaignDetail.candidates.gatePending")}
                          />
                        )}
                      </div>
                      <CandidateIdentity candidate={candidate} />
                      <CandidateDiff
                        campaignId={campaign.id}
                        candidateId={candidate.id}
                      />
                      {project && (
                        <CandidatePullRequest
                          campaignId={campaign.id}
                          candidateId={candidate.id}
                          projectId={project.id}
                          candidateCommitSha={candidate.commit_sha}
                        />
                      )}
                      <CampaignDelivery
                        campaignId={campaign.id}
                        candidateId={candidate.id}
                      />
                      <div className="campaign-actions">
                        <Button size="sm" onClick={() => selectTab("evidence")}>
                          {t("campaignDetail.candidates.viewEvidence")}
                        </Button>
                        <Button size="sm" onClick={() => selectTab("gate")}>
                          {t("campaignDetail.candidates.viewGate")}
                        </Button>
                      </div>
                    </Panel>
                  );
                })
              )}
            </TabPanel>
          )}

          {tab === "evidence" && (
            <TabPanel id="evidence">
              {detail.candidates.length === 0 ? (
                <EmptyState
                  title={t("campaignDetail.evidence.emptyTitle")}
                  description={t("campaignDetail.evidence.emptyDescription")}
                />
              ) : (
                detail.candidates.map((candidate) => {
                  const candidateReceipts = receipts[candidate.id] ?? [];
                  return (
                    <Panel key={candidate.id}>
                      <div className="section-heading">
                        <h2>
                          {t("campaignDetail.candidateHeading", {
                            id: shortId(candidate.id),
                          })}
                        </h2>
                        <span className="muted">
                          {t("campaignDetail.evidence.independent")}
                        </span>
                      </div>
                      <p>
                        <CandidateFinalSourceBadge
                          source={candidate.final_source}
                        />
                      </p>
                      <ReceiptEvidenceTable receipts={candidateReceipts} />
                      <ReceiptModelProvenance receipts={candidateReceipts} />
                      <h3>{t("campaignDetail.evidence.reviewFindings")}</h3>
                      <ReviewFindings receipts={candidateReceipts} />
                    </Panel>
                  );
                })
              )}
            </TabPanel>
          )}

          {tab === "gate" && (
            <TabPanel id="gate">
              {detail.candidates.length === 0 ? (
                <EmptyState
                  title={t("campaignDetail.gate.emptyTitle")}
                  description={t("campaignDetail.gate.emptyDescription")}
                />
              ) : (
                detail.candidates.map((candidate) => (
                  <Panel key={candidate.id}>
                    <div className="section-heading">
                      <h2>
                        {t("campaignDetail.candidateHeading", {
                          id: shortId(candidate.id),
                        })}
                      </h2>
                      <StatusBadge
                        status={gates[candidate.id]?.outcome ?? "PENDING"}
                      />
                    </div>
                    <QualityGatePanel
                      gate={gates[candidate.id] ?? null}
                      candidateId={candidate.id}
                      finalSource={candidate.final_source}
                    />
                    <CheapOpsPanel candidateId={candidate.id} />
                  </Panel>
                ))
              )}
            </TabPanel>
          )}

          {tab === "agentRuntime" && (
            <TabPanel id="agentRuntime">
              <CampaignAgentRuntime
                key={campaignId}
                campaignId={campaignId}
                campaignStatus={campaign.status}
                planRequestId={lead?.request.id ?? null}
                attempts={detail.tasks.flatMap((task) =>
                  task.attempt_id
                    ? [
                        {
                          unitId: task.unit_id,
                          attemptId: task.attempt_id,
                          status: task.status,
                        },
                      ]
                    : [],
                )}
              />
            </TabPanel>
          )}

          {tab === "budget" && (
            <TabPanel id="budget">
              <CampaignBudgetPanel
                authorization={authorization}
                detail={detail}
                sessions={sessions}
                lead={lead}
                turnRecords={turnRecords}
                totalInput={totalInput}
                totalOutput={totalOutput}
                unmeasuredSessions={unmeasuredSessions}
                stageTelemetry={stageTelemetry}
              />
            </TabPanel>
          )}

          {tab === "events" && (
            <TabPanel id="events">
              <CampaignEventsPanel
                campaign={campaign}
                detail={detail}
                lead={lead}
                leadBlocked={leadBlocked}
                leadFailed={leadFailed}
                unresolvedSessions={unresolvedSessions}
                unconfirmedTermination={unconfirmedTermination}
              />
            </TabPanel>
          )}
        </div>
        <CampaignPulse
          detail={detail}
          gates={gates}
          receipts={receipts}
          sessions={sessions}
          lead={lead}
        />
      </div>
    </div>
  );
}
