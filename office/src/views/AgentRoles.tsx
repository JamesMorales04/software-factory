import { useCallback, useEffect, useRef, useState } from "react";
import { useSearchParams } from "react-router-dom";
import {
  type PolicyAuditState,
  RuntimePolicyEditor,
  SupervisorPolicyEditor,
} from "../components/agent-roles/AgentPolicyEditors";
import { AgentRoleEditor } from "../components/agent-roles/AgentRoleEditor";
import { AgentRoleMatrix } from "../components/agent-roles/AgentRoleMatrix";
import type { ProbeErrorView } from "../components/agent-roles/CapabilityProbePanel";
import { Button } from "../components/ui/Button";
import {
  EmptyState,
  ErrorState,
  LoadingState,
  Panel,
} from "../components/ui/Surface";
import type {
  AgentCapabilityProbeResult,
  AgentModelCapabilities,
  AgentRoleConfigView,
  AgentRoleRouteInput,
  AgentRuntimePolicy,
  AgentRuntimePolicyView,
  AgentSupervisorPolicy,
  AgentSupervisorPolicyView,
} from "../coreApi";
import { CoreApiError, coreApi } from "../coreApi";
import { formatTimestamp } from "../format";
import { useI18n } from "../i18n";

interface AgentPolicies {
  runtime: AgentRuntimePolicyView;
  supervisor: AgentSupervisorPolicyView;
}

interface RoleAuditState extends PolicyAuditState {
  role: string | null;
}

interface ProbeState {
  role: string | null;
  provider: string;
  model: string;
  running: boolean;
  result: AgentCapabilityProbeResult | null;
  error: ProbeErrorView | null;
}

interface RoleFeedback {
  role: string | null;
  busy: boolean;
  error: string | null;
  notice: string | null;
  stale: boolean;
}

const EMPTY_AUDIT: PolicyAuditState = {
  entries: null,
  error: null,
  loading: false,
};

const EMPTY_PROBE: ProbeState = {
  role: null,
  provider: "",
  model: "",
  running: false,
  result: null,
  error: null,
};

const EMPTY_ROLE_FEEDBACK: RoleFeedback = {
  role: null,
  busy: false,
  error: null,
  notice: null,
  stale: false,
};

function sortRoles(roles: AgentRoleConfigView[]): AgentRoleConfigView[] {
  return [...roles].sort(
    (left, right) =>
      left.definition.sortOrder - right.definition.sortOrder ||
      left.role.localeCompare(right.role),
  );
}

function errorText(cause: unknown, t: ReturnType<typeof useI18n>["t"]): string {
  if (cause instanceof CoreApiError) {
    return t("agentRoles.error.typed", {
      status: cause.status,
      code: cause.code ?? "—",
      message: cause.message,
    });
  }
  if (cause instanceof Error && cause.message !== "") return cause.message;
  return t("agentRoles.error.unknown");
}

function probeError(
  cause: unknown,
  t: ReturnType<typeof useI18n>["t"],
): ProbeErrorView {
  if (cause instanceof CoreApiError) {
    return {
      status: cause.status,
      code: cause.code,
      message: cause.message,
    };
  }
  return {
    status: null,
    code: null,
    message:
      cause instanceof Error && cause.message !== ""
        ? cause.message
        : t("agentRoles.error.unknown"),
  };
}

export function AgentRoles() {
  const { t } = useI18n();
  const [searchParams, setSearchParams] = useSearchParams();
  const [roles, setRoles] = useState<AgentRoleConfigView[]>([]);
  const [capabilities, setCapabilities] = useState<AgentModelCapabilities[]>(
    [],
  );
  const [policies, setPolicies] = useState<AgentPolicies | null>(null);
  const [selectedRole, setSelectedRole] = useState<string | null>(null);
  const [loaded, setLoaded] = useState(false);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [lastLoadedAt, setLastLoadedAt] = useState<string | null>(null);
  const [refreshing, setRefreshing] = useState(false);
  const [roleFeedback, setRoleFeedback] =
    useState<RoleFeedback>(EMPTY_ROLE_FEEDBACK);
  const [roleDirty, setRoleDirty] = useState(false);
  const [confirmRefresh, setConfirmRefresh] = useState(false);
  const [pendingRole, setPendingRole] = useState<string | null>(null);
  const [reloadNonce, setReloadNonce] = useState(0);
  const [runtimeBusy, setRuntimeBusy] = useState(false);
  const [runtimeError, setRuntimeError] = useState<string | null>(null);
  const [runtimeNotice, setRuntimeNotice] = useState<string | null>(null);
  const [runtimeStale, setRuntimeStale] = useState(false);
  const [supervisorBusy, setSupervisorBusy] = useState(false);
  const [supervisorError, setSupervisorError] = useState<string | null>(null);
  const [supervisorNotice, setSupervisorNotice] = useState<string | null>(null);
  const [supervisorStale, setSupervisorStale] = useState(false);
  const [roleAudit, setRoleAudit] = useState<RoleAuditState>({
    ...EMPTY_AUDIT,
    role: null,
  });
  const [runtimeAudit, setRuntimeAudit] =
    useState<PolicyAuditState>(EMPTY_AUDIT);
  const [supervisorAudit, setSupervisorAudit] =
    useState<PolicyAuditState>(EMPTY_AUDIT);
  const [probe, setProbe] = useState<ProbeState>(EMPTY_PROBE);
  const [auditRefreshToken, setAuditRefreshToken] = useState(0);

  const requestedRole = useRef(searchParams.get("role"));
  const refreshingRef = useRef(false);
  const selectedRoleRef = useRef<string | null>(null);

  const loadRoleAudit = useCallback(
    async (role: string) => {
      setRoleAudit({ role, entries: null, error: null, loading: true });
      try {
        const result = await coreApi.agentRoleAudit(role);
        setRoleAudit((current) =>
          current.role === role
            ? { role, entries: result.audit, error: null, loading: false }
            : current,
        );
      } catch (cause) {
        setRoleAudit((current) =>
          current.role === role
            ? {
                role,
                entries: null,
                error:
                  cause instanceof CoreApiError
                    ? cause.message
                    : t("agentRoles.audit.requestFailed"),
                loading: false,
              }
            : current,
        );
      }
    },
    [t],
  );

  const loadRuntimeAudit = useCallback(async () => {
    setRuntimeAudit((current) => ({ ...current, loading: true, error: null }));
    try {
      const result = await coreApi.agentRuntimePolicyAudit();
      setRuntimeAudit({
        entries: result.audit,
        error: null,
        loading: false,
      });
    } catch (cause) {
      setRuntimeAudit({
        entries: null,
        error:
          cause instanceof CoreApiError
            ? cause.message
            : t("agentRoles.audit.requestFailed"),
        loading: false,
      });
    }
  }, [t]);

  const loadSupervisorAudit = useCallback(async () => {
    setSupervisorAudit((current) => ({
      ...current,
      loading: true,
      error: null,
    }));
    try {
      const result = await coreApi.agentSupervisorPolicyAudit();
      setSupervisorAudit({
        entries: result.audit,
        error: null,
        loading: false,
      });
    } catch (cause) {
      setSupervisorAudit({
        entries: null,
        error:
          cause instanceof CoreApiError
            ? cause.message
            : t("agentRoles.audit.requestFailed"),
        loading: false,
      });
    }
  }, [t]);

  const load = useCallback(async () => {
    if (refreshingRef.current) return;
    refreshingRef.current = true;
    setRefreshing(true);
    try {
      const [roleResponse, capabilityResponse, policyResponse] =
        await Promise.all([
          coreApi.listAgentRoles(),
          coreApi.listAgentModelCapabilities(),
          coreApi.getAgentPolicies(),
        ]);
      const sorted = sortRoles(roleResponse.roles);
      setRoles(sorted);
      setCapabilities(capabilityResponse.capabilities);
      setPolicies(policyResponse);
      const current = selectedRoleRef.current;
      const next =
        current && sorted.some((role) => role.role === current)
          ? current
          : requestedRole.current &&
              sorted.some((role) => role.role === requestedRole.current)
            ? requestedRole.current
            : (sorted[0]?.role ?? null);
      selectedRoleRef.current = next;
      setSelectedRole(next);
      setRoleFeedback(EMPTY_ROLE_FEEDBACK);
      setRoleDirty(false);
      setConfirmRefresh(false);
      setPendingRole(null);
      setProbe(EMPTY_PROBE);
      setRuntimeError(null);
      setRuntimeNotice(null);
      setRuntimeStale(false);
      setSupervisorError(null);
      setSupervisorNotice(null);
      setSupervisorStale(false);
      setAuditRefreshToken((value) => value + 1);
      setReloadNonce((value) => value + 1);
      setLastLoadedAt(new Date().toISOString());
      setLoaded(true);
      setLoadError(null);
      void loadRuntimeAudit();
      void loadSupervisorAudit();
    } catch (cause) {
      setLoadError(errorText(cause, t));
    } finally {
      refreshingRef.current = false;
      setRefreshing(false);
    }
  }, [t, loadRuntimeAudit, loadSupervisorAudit]);

  useEffect(() => {
    void load();
  }, [load]);

  useEffect(() => {
    if (!selectedRole) return;
    void auditRefreshToken;
    void loadRoleAudit(selectedRole);
  }, [selectedRole, auditRefreshToken, loadRoleAudit]);

  const commitRoleSelection = useCallback(
    (role: string) => {
      const changing = role !== selectedRoleRef.current;
      selectedRoleRef.current = role;
      setSelectedRole(role);
      if (changing) {
        setRoleFeedback({ ...EMPTY_ROLE_FEEDBACK, role });
        setRoleDirty(false);
        setConfirmRefresh(false);
      }
      setPendingRole(null);
      const params = new URLSearchParams(searchParams);
      params.set("role", role);
      setSearchParams(params, { replace: true });
    },
    [searchParams, setSearchParams],
  );

  const requestRoleSelection = useCallback(
    (role: string) => {
      if (role === selectedRoleRef.current) return;
      if (roleDirty) {
        setPendingRole(role);
        return;
      }
      commitRoleSelection(role);
    },
    [commitRoleSelection, roleDirty],
  );

  const applyUpdatedRole = useCallback((updated: AgentRoleConfigView) => {
    setRoles((current) =>
      sortRoles(
        current.map((role) => (role.role === updated.role ? updated : role)),
      ),
    );
    if (updated.role === "supervisor") {
      setPolicies((current) =>
        current
          ? {
              ...current,
              supervisor: { ...current.supervisor, route: updated },
            }
          : current,
      );
    }
  }, []);

  const refreshRoles = useCallback(async () => {
    try {
      const response = await coreApi.listAgentRoles();
      const sorted = sortRoles(response.roles);
      setRoles(sorted);
      const supervisor = sorted.find((role) => role.role === "supervisor");
      if (supervisor) {
        setPolicies((current) =>
          current
            ? {
                ...current,
                supervisor: { ...current.supervisor, route: supervisor },
              }
            : current,
        );
      }
      setSelectedRole((current) =>
        current && sorted.some((role) => role.role === current)
          ? current
          : (sorted[0]?.role ?? null),
      );
      setLoadError(null);
    } catch (cause) {
      setLoadError(errorText(cause, t));
    }
  }, [t]);

  function setRoleBusy(role: string) {
    setRoleFeedback({
      role,
      busy: true,
      error: null,
      notice: null,
      stale: false,
    });
  }

  function settleRoleFeedback(
    role: string,
    patch: Partial<Omit<RoleFeedback, "role">>,
  ) {
    setRoleFeedback((current) =>
      current.role === role ? { ...current, ...patch, role } : current,
    );
  }

  function invalidateProbe(role: string) {
    setProbe((current) => (current.role === role ? EMPTY_PROBE : current));
  }

  async function saveRole(
    view: AgentRoleConfigView,
    input: AgentRoleRouteInput,
  ) {
    setRoleBusy(view.role);
    try {
      const updated = await coreApi.updateAgentRole(
        view.role,
        view.revision,
        input,
      );
      applyUpdatedRole(updated);
      invalidateProbe(updated.role);
      setRoleDirty(false);
      settleRoleFeedback(updated.role, {
        busy: false,
        error: null,
        stale: false,
        notice: t("agentRoles.editor.saved", {
          revision: updated.revision,
        }),
      });
      void loadRoleAudit(updated.role);
    } catch (cause) {
      settleRoleFeedback(view.role, {
        busy: false,
        error: errorText(cause, t),
        stale: cause instanceof CoreApiError && cause.status === 409,
      });
    }
  }

  async function resetRole(view: AgentRoleConfigView) {
    setRoleBusy(view.role);
    try {
      const updated = await coreApi.resetAgentRole(view.role);
      applyUpdatedRole(updated);
      invalidateProbe(updated.role);
      setRoleDirty(false);
      settleRoleFeedback(updated.role, {
        busy: false,
        error: null,
        stale: false,
        notice: t("agentRoles.editor.resetDone", {
          revision: updated.revision,
        }),
      });
      void loadRoleAudit(updated.role);
    } catch (cause) {
      settleRoleFeedback(view.role, {
        busy: false,
        error: errorText(cause, t),
        stale: cause instanceof CoreApiError && cause.status === 409,
      });
    }
  }

  async function reloadRole(view: AgentRoleConfigView) {
    setRoleBusy(view.role);
    try {
      const updated = await coreApi.getAgentRole(view.role);
      applyUpdatedRole(updated);
      invalidateProbe(updated.role);
      setRoleDirty(false);
      settleRoleFeedback(updated.role, {
        busy: false,
        error: null,
        stale: false,
        notice: t("agentRoles.editor.reloaded", {
          revision: updated.revision,
        }),
      });
      void loadRoleAudit(updated.role);
    } catch (cause) {
      settleRoleFeedback(view.role, {
        busy: false,
        error: errorText(cause, t),
      });
    }
  }

  async function runProbe(view: AgentRoleConfigView) {
    if (roleDirty && view.role !== selectedRoleRef.current) {
      setPendingRole(view.role);
      return;
    }
    commitRoleSelection(view.role);
    const provider = view.effectiveRoute.provider;
    const model = view.effectiveRoute.model;
    setProbe({
      role: view.role,
      provider,
      model,
      running: true,
      result: null,
      error: null,
    });
    try {
      const result = await coreApi.probeAgentModelCapability(provider, model);
      setProbe({
        role: view.role,
        provider,
        model,
        running: false,
        result,
        error: null,
      });
      setCapabilities((current) => {
        const next = current.filter(
          (entry) =>
            !(
              entry.provider === result.capability.provider &&
              entry.model === result.capability.model
            ),
        );
        return [...next, result.capability];
      });
      await refreshRoles();
    } catch (cause) {
      setProbe({
        role: view.role,
        provider,
        model,
        running: false,
        result: null,
        error: probeError(cause, t),
      });
    }
  }

  async function saveRuntime(policy: AgentRuntimePolicy) {
    if (!policies) return;
    setRuntimeBusy(true);
    setRuntimeError(null);
    setRuntimeNotice(null);
    setRuntimeStale(false);
    try {
      const updated = await coreApi.updateAgentRuntimePolicy(
        policies.runtime.revision,
        policy,
      );
      setPolicies((current) =>
        current ? { ...current, runtime: updated } : current,
      );
      setRuntimeNotice(
        t("agentRoles.runtime.saved", { revision: updated.revision }),
      );
      await refreshRoles();
      void loadRuntimeAudit();
    } catch (cause) {
      setRuntimeError(errorText(cause, t));
      if (cause instanceof CoreApiError && cause.status === 409) {
        setRuntimeStale(true);
      }
    } finally {
      setRuntimeBusy(false);
    }
  }

  async function resetRuntime() {
    if (!policies) return;
    setRuntimeBusy(true);
    setRuntimeError(null);
    setRuntimeNotice(null);
    setRuntimeStale(false);
    try {
      const updated = await coreApi.resetAgentRuntimePolicy();
      setPolicies((current) =>
        current ? { ...current, runtime: updated } : current,
      );
      setRuntimeNotice(
        t("agentRoles.runtime.resetDone", { revision: updated.revision }),
      );
      await refreshRoles();
      void loadRuntimeAudit();
    } catch (cause) {
      setRuntimeError(errorText(cause, t));
      if (cause instanceof CoreApiError && cause.status === 409) {
        setRuntimeStale(true);
      }
    } finally {
      setRuntimeBusy(false);
    }
  }

  async function saveSupervisor(policy: AgentSupervisorPolicy) {
    if (!policies) return;
    setSupervisorBusy(true);
    setSupervisorError(null);
    setSupervisorNotice(null);
    setSupervisorStale(false);
    try {
      const updated = await coreApi.updateAgentSupervisorPolicy(
        policies.supervisor.revision,
        policy,
      );
      setPolicies((current) =>
        current ? { ...current, supervisor: updated } : current,
      );
      setSupervisorNotice(
        t("agentRoles.supervisor.saved", { revision: updated.revision }),
      );
      void loadSupervisorAudit();
    } catch (cause) {
      setSupervisorError(errorText(cause, t));
      if (cause instanceof CoreApiError && cause.status === 409) {
        setSupervisorStale(true);
      }
    } finally {
      setSupervisorBusy(false);
    }
  }

  async function resetSupervisor() {
    if (!policies) return;
    setSupervisorBusy(true);
    setSupervisorError(null);
    setSupervisorNotice(null);
    setSupervisorStale(false);
    try {
      const updated = await coreApi.resetAgentSupervisorPolicy();
      setPolicies((current) =>
        current ? { ...current, supervisor: updated } : current,
      );
      setSupervisorNotice(
        t("agentRoles.supervisor.resetDone", { revision: updated.revision }),
      );
      void loadSupervisorAudit();
    } catch (cause) {
      setSupervisorError(errorText(cause, t));
      if (cause instanceof CoreApiError && cause.status === 409) {
        setSupervisorStale(true);
      }
    } finally {
      setSupervisorBusy(false);
    }
  }

  async function reloadPolicies() {
    setRuntimeBusy(true);
    setSupervisorBusy(true);
    setRuntimeError(null);
    setSupervisorError(null);
    try {
      const response = await coreApi.getAgentPolicies();
      setPolicies(response);
      setRuntimeStale(false);
      setSupervisorStale(false);
    } catch (cause) {
      const message = errorText(cause, t);
      setRuntimeError(message);
      setSupervisorError(message);
    } finally {
      setRuntimeBusy(false);
      setSupervisorBusy(false);
    }
  }

  function requestRefresh() {
    if (roleDirty) {
      setConfirmRefresh(true);
      return;
    }
    void load();
  }

  function editSupervisorRoute() {
    if (roleDirty && selectedRoleRef.current !== "supervisor") {
      setPendingRole("supervisor");
      return;
    }
    commitRoleSelection("supervisor");
    const reduced = window.matchMedia?.(
      "(prefers-reduced-motion: reduce)",
    ).matches;
    window.requestAnimationFrame(() => {
      document.getElementById("agent-role-editor")?.scrollIntoView?.({
        behavior: reduced ? "auto" : "smooth",
        block: "start",
      });
    });
  }

  if (!loaded) {
    if (loadError) {
      return (
        <ErrorState
          title={t("agentRoles.unavailableTitle")}
          message={loadError}
          action={
            <Button onClick={() => void load()}>{t("common.retry")}</Button>
          }
        />
      );
    }
    return <LoadingState label={t("agentRoles.loading")} />;
  }

  const selected =
    roles.find((role) => role.role === selectedRole) ?? roles[0] ?? null;
  const selectedFeedback =
    selected !== null && roleFeedback.role === selected.role
      ? roleFeedback
      : EMPTY_ROLE_FEEDBACK;
  const pendingRoleName =
    roles.find((role) => role.role === pendingRole)?.definition.displayName ??
    pendingRole ??
    "";
  const probeForSelected =
    selected !== null &&
    selected.capabilities !== null &&
    probe.role === selected.role &&
    probe.provider === selected.effectiveRoute.provider &&
    probe.model === selected.effectiveRoute.model &&
    (probe.result === null ||
      probe.result.capability.evidenceRef === selected.capabilities.evidenceRef)
      ? probe
      : EMPTY_PROBE;
  const roleAuditForSelected =
    selected !== null && roleAudit.role === selected.role
      ? roleAudit
      : { ...EMPTY_AUDIT, role: selected?.role ?? null };

  return (
    <div className="agent-roles">
      <div className="agent-roles-head">
        <div>
          <h2>{t("agentRoles.title")}</h2>
          <p className="muted">{t("agentRoles.description")}</p>
        </div>
        <div className="agent-roles-head-actions">
          <span className="muted">
            {t("agentRoles.meta.roles", { count: roles.length })}
          </span>
          <span className="muted">
            {t("agentRoles.meta.fetched", {
              date: lastLoadedAt ? formatTimestamp(lastLoadedAt) : "—",
            })}
          </span>
          {refreshing && (
            <span className="muted" role="status">
              {t("agentRoles.refreshing")}
            </span>
          )}
          {roleDirty && (
            <span className="warning">{t("agentRoles.editor.unsaved")}</span>
          )}
          <Button
            size="sm"
            busy={refreshing || selectedFeedback.busy}
            disabled={
              refreshing ||
              selectedFeedback.busy ||
              runtimeBusy ||
              supervisorBusy
            }
            onClick={requestRefresh}
          >
            {t("agentRoles.refresh")}
          </Button>
        </div>
      </div>

      {loadError && (
        <div className="ui-callout ui-callout--danger" role="alert">
          <p>{t("agentRoles.error.stale", { error: loadError })}</p>
          <Button size="sm" onClick={requestRefresh}>
            {t("common.retry")}
          </Button>
        </div>
      )}

      {confirmRefresh && (
        <div className="ui-callout ui-callout--attention" role="alert">
          <p>{t("agentRoles.editor.confirmRefresh")}</p>
          <div className="row">
            <Button
              size="sm"
              variant="danger"
              disabled={refreshing}
              onClick={() => {
                setConfirmRefresh(false);
                void load();
              }}
            >
              {t("agentRoles.editor.confirmRefreshAction")}
            </Button>
            <Button
              size="sm"
              disabled={refreshing}
              onClick={() => setConfirmRefresh(false)}
            >
              {t("common.cancel")}
            </Button>
          </div>
        </div>
      )}

      {pendingRole && (
        <div className="ui-callout ui-callout--attention" role="alert">
          <p>
            {t("agentRoles.editor.confirmRoleSwitch", {
              role: pendingRoleName,
            })}
          </p>
          <div className="row">
            <Button
              size="sm"
              variant="danger"
              onClick={() => commitRoleSelection(pendingRole)}
            >
              {t("agentRoles.editor.confirmRoleSwitchAction")}
            </Button>
            <Button size="sm" onClick={() => setPendingRole(null)}>
              {t("common.cancel")}
            </Button>
          </div>
        </div>
      )}

      {roles.length === 0 ? (
        <EmptyState
          title={t("agentRoles.emptyTitle")}
          description={t("agentRoles.emptyDescription")}
          action={
            <Button onClick={requestRefresh}>{t("agentRoles.refresh")}</Button>
          }
        />
      ) : (
        <>
          <Panel className="agent-roles-matrix-panel">
            <AgentRoleMatrix
              roles={roles}
              selectedRole={selected?.role ?? null}
              onSelect={requestRoleSelection}
              onProbe={(role) => void runProbe(role)}
              probingRole={probe.running ? probe.role : null}
            />
          </Panel>

          {selected && (
            <div id="agent-role-editor">
              <AgentRoleEditor
                key={`${selected.role}:${selected.revision}:${reloadNonce}`}
                role={selected}
                capabilities={capabilities}
                busy={selectedFeedback.busy}
                saveError={selectedFeedback.error}
                notice={selectedFeedback.notice}
                staleRevision={selectedFeedback.stale}
                probe={{
                  running: probeForSelected.running,
                  result: probeForSelected.result,
                  error: probeForSelected.error,
                }}
                audit={{
                  entries: roleAuditForSelected.entries,
                  error: roleAuditForSelected.error,
                  loading: roleAuditForSelected.loading,
                }}
                onSave={(input) => void saveRole(selected, input)}
                onReset={() => void resetRole(selected)}
                onReload={() => void reloadRole(selected)}
                onProbe={() => void runProbe(selected)}
                onRetryAudit={() => void loadRoleAudit(selected.role)}
                onDirtyChange={setRoleDirty}
              />
            </div>
          )}
        </>
      )}

      {policies && (
        <>
          <RuntimePolicyEditor
            key={`runtime:${policies.runtime.revision}`}
            view={policies.runtime}
            busy={runtimeBusy}
            saveError={runtimeError}
            notice={runtimeNotice}
            staleRevision={runtimeStale}
            audit={runtimeAudit}
            onSave={(policy) => void saveRuntime(policy)}
            onReset={() => void resetRuntime()}
            onReload={() => void reloadPolicies()}
            onRetryAudit={() => void loadRuntimeAudit()}
          />
          <SupervisorPolicyEditor
            key={`supervisor:${policies.supervisor.revision}:${policies.supervisor.route.revision}`}
            view={policies.supervisor}
            busy={supervisorBusy}
            saveError={supervisorError}
            notice={supervisorNotice}
            staleRevision={supervisorStale}
            audit={supervisorAudit}
            onSave={(policy) => void saveSupervisor(policy)}
            onReset={() => void resetSupervisor()}
            onReload={() => void reloadPolicies()}
            onRetryAudit={() => void loadSupervisorAudit()}
            onEditRoute={editSupervisorRoute}
          />
        </>
      )}
    </div>
  );
}
