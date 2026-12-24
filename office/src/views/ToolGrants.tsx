import {
  type FormEvent,
  useCallback,
  useEffect,
  useRef,
  useState,
} from "react";
import { ToolCatalogPanel } from "../components/agent-tools/ToolCatalogPanel";
import { ToolGrantList } from "../components/agent-tools/ToolGrantList";
import {
  ToolGrantPolicyEditor,
  type ToolPolicyAuditState,
} from "../components/agent-tools/ToolGrantPolicyEditor";
import { ToolOwnerRequestList } from "../components/agent-tools/ToolOwnerRequestList";
import {
  TOOL_GRANT_STATES,
  TOOL_OWNER_REQUEST_STATES,
  toolGrantPolicyDraftFromPolicy,
  validateToolGrantDraft,
} from "../components/agent-tools/toolGrantDraft";
import { ownerDecisionOutcome } from "../components/agent-tools/toolGrantResolution";
import { Button } from "../components/ui/Button";
import { Input, Select } from "../components/ui/Field";
import {
  ErrorState,
  LoadingState,
  PageHeader,
  Panel,
} from "../components/ui/Surface";
import {
  type AgentToolAcquisitionPolicy,
  type AgentToolCatalogEntry,
  type AgentToolCatalogSource,
  type AgentToolCatalogSourceKind,
  type AgentToolGrant,
  type AgentToolGrantPolicyView,
  type AgentToolOwnerRequestRecord,
  CoreApiError,
  coreApi,
} from "../coreApi";
import { formatTimestamp } from "../format";
import { useI18n } from "../i18n";

interface GrantFilters {
  campaignId: string;
  attemptId: string;
  toolId: string;
  state: string;
}

const EMPTY_FILTERS: GrantFilters = {
  campaignId: "",
  attemptId: "",
  toolId: "",
  state: "ALL",
};

const EMPTY_AUDIT: ToolPolicyAuditState = {
  entries: null,
  error: null,
  loading: false,
};

function errorText(cause: unknown, t: ReturnType<typeof useI18n>["t"]): string {
  if (cause instanceof CoreApiError) {
    if (cause.status === 401) return t("toolGrants.error.unauthorized");
    if (cause.code === "OWNER_DEVICE_SESSION_REQUIRED") {
      return t("toolGrants.error.ownerSessionRequired");
    }
    if (cause.status === 403) {
      return cause.code
        ? t("toolGrants.error.forbiddenCode", { code: cause.code })
        : t("toolGrants.error.forbidden");
    }
    if (cause.status === 404) return t("toolGrants.error.notFound");
    if (cause.status === 409) {
      if (cause.code === "AGENT_TOOL_POLICY_REVISION_CHANGED") {
        return t("toolGrants.error.policyRevisionChanged");
      }
      if (cause.code === "AGENT_TOOL_OWNER_REQUEST_DECIDED") {
        return t("toolGrants.error.ownerRequestDecided");
      }
      if (cause.code === "AGENT_TOOL_GRANT_REVOKED") {
        return t("toolGrants.error.grantRevoked");
      }
      return t("toolGrants.error.conflict", {
        message: cause.message,
      });
    }
    if (cause.status === 503 && cause.code === "AGENT_TOOL_POLICY_DISABLED") {
      return t("toolGrants.error.policyDisabled");
    }
    return t("toolGrants.error.typed", {
      status: cause.status,
      code: cause.code ?? "—",
      message: cause.message,
    });
  }
  if (cause instanceof Error && cause.message !== "") return cause.message;
  return t("toolGrants.error.unknown");
}

export function ToolGrants() {
  const { t, locale } = useI18n();
  const [policy, setPolicy] = useState<AgentToolGrantPolicyView | null>(null);
  const [policyLoading, setPolicyLoading] = useState(true);
  const [policyLoadError, setPolicyLoadError] = useState<string | null>(null);
  const [policyBusy, setPolicyBusy] = useState(false);
  const [policyError, setPolicyError] = useState<string | null>(null);
  const [policyNotice, setPolicyNotice] = useState<string | null>(null);
  const [policyStale, setPolicyStale] = useState(false);
  const [policyDirty, setPolicyDirty] = useState(false);
  const [policyReloadNonce, setPolicyReloadNonce] = useState(0);
  const [audit, setAudit] = useState<ToolPolicyAuditState>(EMPTY_AUDIT);

  const [sources, setSources] = useState<AgentToolCatalogSource[]>([]);
  const [entries, setEntries] = useState<AgentToolCatalogEntry[]>([]);
  const [sourcesLoading, setSourcesLoading] = useState(true);
  const [sourcesError, setSourcesError] = useState<string | null>(null);
  const [entriesError, setEntriesError] = useState<string | null>(null);
  const [catalogBusy, setCatalogBusy] = useState(false);
  const [catalogError, setCatalogError] = useState<string | null>(null);
  const [catalogNotice, setCatalogNotice] = useState<string | null>(null);

  const [grants, setGrants] = useState<AgentToolGrant[]>([]);
  const [grantsLoading, setGrantsLoading] = useState(true);
  const [grantsError, setGrantsError] = useState<string | null>(null);
  const [grantsBusy, setGrantsBusy] = useState(false);
  const [grantsNotice, setGrantsNotice] = useState<string | null>(null);
  const [filterDraft, setFilterDraft] = useState<GrantFilters>(EMPTY_FILTERS);
  const [appliedFilters, setAppliedFilters] =
    useState<GrantFilters>(EMPTY_FILTERS);

  const [ownerRequests, setOwnerRequests] = useState<
    AgentToolOwnerRequestRecord[]
  >([]);
  const [ownerState, setOwnerState] = useState("PENDING");
  const [ownerLoading, setOwnerLoading] = useState(true);
  const [ownerError, setOwnerError] = useState<string | null>(null);
  const [ownerBusy, setOwnerBusy] = useState(false);
  const [ownerNotice, setOwnerNotice] = useState<string | null>(null);

  const [refreshing, setRefreshing] = useState(false);
  const [confirmRefresh, setConfirmRefresh] = useState(false);
  const [lastLoadedAt, setLastLoadedAt] = useState<string | null>(null);
  const [offline, setOffline] = useState(
    typeof navigator !== "undefined" && navigator.onLine === false,
  );
  const mounted = useRef(true);

  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);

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

  const loadAudit = useCallback(async () => {
    setAudit((current) => ({ ...current, loading: true, error: null }));
    try {
      const result = await coreApi.toolGrantPolicyAudit();
      if (!mounted.current) return;
      setAudit({ entries: result.audit, error: null, loading: false });
    } catch (cause) {
      if (!mounted.current) return;
      setAudit({
        entries: null,
        error: errorText(cause, t),
        loading: false,
      });
    }
  }, [t]);

  const loadPolicy = useCallback(async () => {
    setPolicyLoading(true);
    try {
      const view = await coreApi.getToolGrantPolicy();
      if (!mounted.current) return;
      setPolicy(view);
      setPolicyLoadError(null);
      setPolicyStale(false);
      setPolicyReloadNonce((current) => current + 1);
      setLastLoadedAt(new Date().toISOString());
      await loadAudit();
    } catch (cause) {
      if (!mounted.current) return;
      setPolicyLoadError(errorText(cause, t));
    } finally {
      if (mounted.current) setPolicyLoading(false);
    }
  }, [loadAudit, t]);

  const loadCatalog = useCallback(async () => {
    setSourcesLoading(true);
    const [sourcesResult, entriesResult] = await Promise.allSettled([
      coreApi.listToolCatalogSources(),
      coreApi.listToolCatalog(),
    ]);
    if (!mounted.current) return;
    if (sourcesResult.status === "fulfilled") {
      setSources(sourcesResult.value.sources);
      setSourcesError(null);
    } else {
      setSourcesError(errorText(sourcesResult.reason, t));
    }
    if (entriesResult.status === "fulfilled") {
      setEntries(entriesResult.value.entries);
      setEntriesError(null);
    } else {
      setEntriesError(errorText(entriesResult.reason, t));
    }
    setSourcesLoading(false);
  }, [t]);

  const fetchGrants = useCallback(
    async (filters: GrantFilters) => {
      setGrantsLoading(true);
      try {
        const result = await coreApi.listToolGrants({
          campaignId: filters.campaignId,
          attemptId: filters.attemptId,
          toolId: filters.toolId,
          state: filters.state === "ALL" ? undefined : filters.state,
        });
        if (!mounted.current) return;
        setGrants(result.grants);
        setGrantsError(null);
        setLastLoadedAt(new Date().toISOString());
      } catch (cause) {
        if (!mounted.current) return;
        setGrantsError(errorText(cause, t));
      } finally {
        if (mounted.current) setGrantsLoading(false);
      }
    },
    [t],
  );

  const fetchOwnerRequests = useCallback(
    async (state: string) => {
      setOwnerLoading(true);
      try {
        const result = await coreApi.listToolOwnerRequests(
          state === "ALL" ? undefined : state,
        );
        if (!mounted.current) return;
        setOwnerRequests(result.requests);
        setOwnerError(null);
        setLastLoadedAt(new Date().toISOString());
      } catch (cause) {
        if (!mounted.current) return;
        setOwnerError(errorText(cause, t));
      } finally {
        if (mounted.current) setOwnerLoading(false);
      }
    },
    [t],
  );

  useEffect(() => {
    void loadPolicy();
    void loadCatalog();
  }, [loadPolicy, loadCatalog]);

  useEffect(() => {
    void fetchGrants(appliedFilters);
  }, [appliedFilters, fetchGrants]);

  useEffect(() => {
    void fetchOwnerRequests(ownerState);
  }, [ownerState, fetchOwnerRequests]);

  function requestRefresh() {
    if (policyDirty) {
      setConfirmRefresh(true);
      return;
    }
    void refreshAll();
  }

  async function refreshAll() {
    setConfirmRefresh(false);
    setRefreshing(true);
    await Promise.allSettled([
      loadPolicy(),
      loadCatalog(),
      fetchGrants(appliedFilters),
      fetchOwnerRequests(ownerState),
    ]);
    if (mounted.current) setRefreshing(false);
  }

  async function savePolicy(
    next: AgentToolAcquisitionPolicy,
    reason: string,
  ): Promise<boolean> {
    if (!policy) return false;
    setPolicyBusy(true);
    setPolicyError(null);
    setPolicyNotice(null);
    setPolicyStale(false);
    try {
      const view = await coreApi.updateToolGrantPolicy(
        policy.revision,
        next,
        reason,
      );
      if (!mounted.current) return false;
      setPolicy(view);
      setPolicyNotice(
        t("toolGrants.policy.saved", { revision: view.revision }),
      );
      await loadAudit();
      return true;
    } catch (cause) {
      if (!mounted.current) return false;
      setPolicyError(errorText(cause, t));
      if (cause instanceof CoreApiError && cause.status === 409) {
        setPolicyStale(true);
      }
      return false;
    } finally {
      if (mounted.current) setPolicyBusy(false);
    }
  }

  async function resetPolicy(reason: string): Promise<boolean> {
    setPolicyBusy(true);
    setPolicyError(null);
    setPolicyNotice(null);
    setPolicyStale(false);
    try {
      const view = await coreApi.resetToolGrantPolicy(reason);
      if (!mounted.current) return false;
      setPolicy(view);
      setPolicyNotice(
        t("toolGrants.policy.resetDone", { revision: view.revision }),
      );
      await loadAudit();
      return true;
    } catch (cause) {
      if (!mounted.current) return false;
      setPolicyError(errorText(cause, t));
      if (cause instanceof CoreApiError && cause.status === 409) {
        setPolicyStale(true);
      }
      return false;
    } finally {
      if (mounted.current) setPolicyBusy(false);
    }
  }

  async function registerSource(input: {
    sourceId: string;
    sourceKind: AgentToolCatalogSourceKind;
    displayName: string;
    sourceUri: string;
    reason: string;
  }): Promise<boolean> {
    setCatalogBusy(true);
    setCatalogError(null);
    setCatalogNotice(null);
    try {
      const source = await coreApi.registerToolCatalogSource(input);
      if (!mounted.current) return false;
      setCatalogNotice(
        t("toolGrants.catalog.registeredNotice", {
          source: source.displayName,
        }),
      );
      await loadCatalog();
      return true;
    } catch (cause) {
      if (!mounted.current) return false;
      setCatalogError(errorText(cause, t));
      return false;
    } finally {
      if (mounted.current) setCatalogBusy(false);
    }
  }

  async function trustSource(
    sourceId: string,
    reason: string,
  ): Promise<boolean> {
    setCatalogBusy(true);
    setCatalogError(null);
    setCatalogNotice(null);
    try {
      const source = await coreApi.trustToolCatalogSource(sourceId, reason);
      if (!mounted.current) return false;
      setCatalogNotice(
        t("toolGrants.catalog.trustedNotice", {
          source: source.displayName,
        }),
      );
      await loadCatalog();
      return true;
    } catch (cause) {
      if (!mounted.current) return false;
      setCatalogError(errorText(cause, t));
      return false;
    } finally {
      if (mounted.current) setCatalogBusy(false);
    }
  }

  async function setPolicySourceTrust(
    sourceId: string,
    trusted: boolean,
    reason: string,
  ): Promise<boolean> {
    if (!policy) return false;
    if (policyDirty) {
      setCatalogError(t("toolGrants.catalog.savePolicyFirst"));
      return false;
    }
    const currentErrors = validateToolGrantDraft(
      toolGrantPolicyDraftFromPolicy(policy.policy),
      t,
    );
    if (Object.keys(currentErrors).length > 0) {
      setCatalogError(t("toolGrants.catalog.invalidPolicy"));
      return false;
    }
    const trustedSources = trusted
      ? [...new Set([...policy.policy.trustedSources, sourceId])]
      : policy.policy.trustedSources.filter((source) => source !== sourceId);
    const nextPolicy = { ...policy.policy, trustedSources };
    const nextErrors = validateToolGrantDraft(
      toolGrantPolicyDraftFromPolicy(nextPolicy),
      t,
    );
    if (Object.keys(nextErrors).length > 0) {
      setCatalogError(t("toolGrants.catalog.invalidPolicy"));
      return false;
    }
    const unchanged =
      trustedSources.length === policy.policy.trustedSources.length &&
      trustedSources.every((source) =>
        policy.policy.trustedSources.includes(source),
      );
    if (unchanged) return true;
    setCatalogBusy(true);
    setCatalogError(null);
    setCatalogNotice(null);
    try {
      const view = await coreApi.updateToolGrantPolicy(
        policy.revision,
        nextPolicy,
        reason,
      );
      if (!mounted.current) return false;
      setPolicy(view);
      setCatalogNotice(
        t(
          trusted
            ? "toolGrants.catalog.addedToPolicyNotice"
            : "toolGrants.catalog.removedFromPolicyNotice",
          { source: sourceId },
        ),
      );
      await loadAudit();
      await loadCatalog();
      return true;
    } catch (cause) {
      if (!mounted.current) return false;
      setCatalogError(
        cause instanceof CoreApiError && cause.status === 409
          ? t("toolGrants.catalog.policyStale")
          : errorText(cause, t),
      );
      if (cause instanceof CoreApiError && cause.status === 409) {
        setPolicyStale(true);
      }
      return false;
    } finally {
      if (mounted.current) setCatalogBusy(false);
    }
  }

  async function revokeGrant(
    grantId: string,
    reason: string,
  ): Promise<boolean> {
    setGrantsBusy(true);
    setGrantsError(null);
    setGrantsNotice(null);
    try {
      await coreApi.revokeToolGrant(grantId, reason);
      if (!mounted.current) return false;
      setGrantsNotice(t("toolGrants.grants.revoked"));
      await fetchGrants(appliedFilters);
      return true;
    } catch (cause) {
      const message = errorText(cause, t);
      await fetchGrants(appliedFilters);
      if (mounted.current) setGrantsError(message);
      return false;
    } finally {
      if (mounted.current) setGrantsBusy(false);
    }
  }

  async function decideOwnerRequest(
    ownerRequestId: string,
    approve: boolean,
    reason: string,
  ): Promise<boolean> {
    setOwnerBusy(true);
    setOwnerError(null);
    setOwnerNotice(null);
    try {
      const resolution = await coreApi.decideToolOwnerRequest(
        ownerRequestId,
        approve,
        reason,
      );
      if (!mounted.current) return false;
      if (resolution.ownerRequest) {
        const decided = resolution.ownerRequest;
        setOwnerRequests((current) =>
          current.map((request) =>
            request.ownerRequestId === decided.ownerRequestId
              ? decided
              : request,
          ),
        );
      }
      const outcome = ownerDecisionOutcome(resolution);
      setOwnerNotice(t(outcome.noticeKey));
      await Promise.all([
        fetchOwnerRequests(ownerState),
        fetchGrants(appliedFilters),
      ]);
      return true;
    } catch (cause) {
      const message = errorText(cause, t);
      await fetchOwnerRequests(ownerState);
      if (mounted.current) setOwnerError(message);
      return false;
    } finally {
      if (mounted.current) setOwnerBusy(false);
    }
  }

  function applyFilters(event: FormEvent) {
    event.preventDefault();
    setAppliedFilters({
      campaignId: filterDraft.campaignId.trim(),
      attemptId: filterDraft.attemptId.trim(),
      toolId: filterDraft.toolId.trim(),
      state: filterDraft.state,
    });
  }

  function clearFilters() {
    setFilterDraft(EMPTY_FILTERS);
    setAppliedFilters(EMPTY_FILTERS);
  }

  const policyProjectionInvalid =
    policy !== null &&
    Object.keys(
      validateToolGrantDraft(toolGrantPolicyDraftFromPolicy(policy.policy), t),
    ).length > 0;

  return (
    <div className="tool-grants-page">
      <PageHeader
        title={t("toolGrants.title")}
        description={t("toolGrants.description")}
        meta={
          <>
            <span>
              {t("toolGrants.meta.fetched", {
                date: lastLoadedAt
                  ? formatTimestamp(lastLoadedAt, locale)
                  : "—",
              })}
            </span>
            <span>
              {t("toolGrants.meta.sources", { count: sources.length })}
            </span>
            <span>{t("toolGrants.meta.grants", { count: grants.length })}</span>
          </>
        }
        actions={
          <Button
            busy={refreshing}
            disabled={refreshing || policyBusy || catalogBusy}
            onClick={requestRefresh}
          >
            {t("toolGrants.refresh")}
          </Button>
        }
      />
      {offline && (
        <p className="ui-callout ui-callout--attention" role="status">
          {t("toolGrants.offline")}
        </p>
      )}
      {confirmRefresh && (
        <div className="ui-callout ui-callout--attention" role="alert">
          <p>{t("toolGrants.refreshConfirm")}</p>
          <div className="row">
            <Button
              variant="danger"
              busy={refreshing}
              disabled={refreshing}
              onClick={() => void refreshAll()}
            >
              {t("toolGrants.refreshConfirmAction")}
            </Button>
            <Button
              disabled={refreshing}
              onClick={() => setConfirmRefresh(false)}
            >
              {t("common.cancel")}
            </Button>
          </div>
        </div>
      )}

      {policyLoading && policy === null ? (
        <Panel>
          <LoadingState label={t("toolGrants.policy.loading")} />
        </Panel>
      ) : policy === null ? (
        <ErrorState
          title={t("toolGrants.policy.loadErrorTitle")}
          message={policyLoadError ?? t("toolGrants.error.unknown")}
          action={
            <Button onClick={() => void loadPolicy()}>
              {t("common.retry")}
            </Button>
          }
        />
      ) : (
        <>
          {policyLoadError && (
            <p className="ui-callout ui-callout--danger" role="alert">
              {t("toolGrants.policy.staleLoad", { error: policyLoadError })}{" "}
              <Button size="sm" onClick={() => void loadPolicy()}>
                {t("common.retry")}
              </Button>
            </p>
          )}
          <ToolGrantPolicyEditor
            key={`${policy.scope.kind}:${policy.revision}:${policy.defaultRevision}:${policy.createdAt}:${policyReloadNonce}`}
            view={policy}
            sources={sources}
            sourcesError={sourcesError}
            busy={policyBusy}
            saveError={policyError}
            notice={policyNotice}
            staleRevision={policyStale}
            audit={audit}
            onSave={savePolicy}
            onReset={resetPolicy}
            onReload={() => void loadPolicy()}
            onRetryAudit={() => void loadAudit()}
            onRetrySources={() => void loadCatalog()}
            onDirtyChange={setPolicyDirty}
          />
        </>
      )}

      <ToolCatalogPanel
        sources={sources}
        entries={entries}
        sourcesLoading={sourcesLoading}
        sourcesError={sourcesError}
        entriesError={entriesError}
        policyTrustedSources={policy?.policy.trustedSources ?? []}
        policyEditsPending={policyDirty}
        policyProjectionInvalid={policyProjectionInvalid}
        busy={catalogBusy}
        actionError={catalogError}
        notice={catalogNotice}
        onRegister={registerSource}
        onTrust={trustSource}
        onSetPolicyTrust={setPolicySourceTrust}
        onRefresh={() => void loadCatalog()}
      />

      <Panel data-testid="tool-grants-panel">
        <div className="tool-grants-section-head">
          <div>
            <h2>{t("toolGrants.grants.title")}</h2>
            <p className="muted">{t("toolGrants.grants.description")}</p>
          </div>
        </div>
        <form className="tool-grants-filters" onSubmit={applyFilters}>
          <Input
            label={t("toolGrants.filters.campaignId")}
            value={filterDraft.campaignId}
            onChange={(event) =>
              setFilterDraft((current) => ({
                ...current,
                campaignId: event.target.value,
              }))
            }
            autoComplete="off"
          />
          <Input
            label={t("toolGrants.filters.attemptId")}
            value={filterDraft.attemptId}
            onChange={(event) =>
              setFilterDraft((current) => ({
                ...current,
                attemptId: event.target.value,
              }))
            }
            autoComplete="off"
          />
          <Input
            label={t("toolGrants.filters.toolId")}
            value={filterDraft.toolId}
            onChange={(event) =>
              setFilterDraft((current) => ({
                ...current,
                toolId: event.target.value,
              }))
            }
            autoComplete="off"
          />
          <Select
            label={t("toolGrants.filters.state")}
            value={filterDraft.state}
            onChange={(event) =>
              setFilterDraft((current) => ({
                ...current,
                state: event.target.value,
              }))
            }
          >
            <option value="ALL">{t("toolGrants.filters.allStates")}</option>
            {TOOL_GRANT_STATES.map((state) => (
              <option value={state} key={state}>
                {t(
                  `toolGrants.grantState.${state}` as
                    | "toolGrants.grantState.ACTIVE"
                    | "toolGrants.grantState.CONSUMED"
                    | "toolGrants.grantState.EXPIRED"
                    | "toolGrants.grantState.REVOKED",
                )}
              </option>
            ))}
          </Select>
          <div className="tool-grants-filter-actions">
            <Button type="submit" variant="primary" disabled={grantsLoading}>
              {t("toolGrants.filters.apply")}
            </Button>
            <Button type="button" onClick={clearFilters}>
              {t("toolGrants.filters.clear")}
            </Button>
          </div>
        </form>
        <ToolGrantList
          grants={grants}
          loading={grantsLoading}
          error={grantsError}
          busy={grantsBusy}
          notice={grantsNotice}
          onRevoke={revokeGrant}
        />
      </Panel>

      <Panel data-testid="tool-owner-requests-panel">
        <div className="tool-grants-section-head">
          <div>
            <h2>{t("toolGrants.owner.title")}</h2>
            <p className="muted">{t("toolGrants.owner.description")}</p>
          </div>
          <Select
            label={t("toolGrants.owner.stateFilter")}
            value={ownerState}
            onChange={(event) => setOwnerState(event.target.value)}
          >
            <option value="ALL">{t("toolGrants.filters.allStates")}</option>
            {TOOL_OWNER_REQUEST_STATES.map((state) => (
              <option value={state} key={state}>
                {t(
                  `toolGrants.ownerState.${state}` as
                    | "toolGrants.ownerState.PENDING"
                    | "toolGrants.ownerState.APPROVED"
                    | "toolGrants.ownerState.DENIED"
                    | "toolGrants.ownerState.EXPIRED",
                )}
              </option>
            ))}
          </Select>
        </div>
        <p className="ui-callout ui-callout--attention">
          {t("toolGrants.owner.authorityNote")}
        </p>
        <ToolOwnerRequestList
          requests={ownerRequests}
          loading={ownerLoading}
          error={ownerError}
          busy={ownerBusy}
          notice={ownerNotice}
          onDecide={decideOwnerRequest}
        />
      </Panel>
    </div>
  );
}
