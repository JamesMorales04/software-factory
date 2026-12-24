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
  ReviewerRouteOverride,
  ReviewerRouteOverrideInput,
  ReviewerSpecialization,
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
  const { t, locale } = useI18n();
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
  const [dirtyRoles, setDirtyRoles] = useState<Record<string, boolean>>({});
  const [runtimeDirty, setRuntimeDirty] = useState(false);
  const [supervisorDirty, setSupervisorDirty] = useState(false);
  const [confirmRefresh, setConfirmRefresh] = useState(false);
  const [pendingRole, setPendingRole] = useState<string | null>(null);
  const [reloadNonce, setReloadNonce] = useState(0);
  const [policyReloadNonce, setPolicyReloadNonce] = useState(0);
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
  const [probes, setProbes] = useState<Record<string, ProbeState>>({});
  const [auditRefreshToken, setAuditRefreshToken] = useState(0);

  const requestedRole = useRef(searchParams.get("role"));
  const refreshingRef = useRef(false);
  const selectedRoleRef = useRef<string | null>(null);
  const initialLoadRef = useRef(false);

  const setRoleDirty = useCallback((role: string, dirty: boolean) => {
    setDirtyRoles((current) => {
      const already = current[role] === true;
      if (already === dirty) return current;
      const next = { ...current };
      if (dirty) next[role] = true;
      else delete next[role];
      return next;
    });
  }, []);

  const roleDirty = selectedRole ? dirtyRoles[selectedRole] === true : false;
  const probingRole =
    Object.values(probes).find((entry) => entry.running)?.role ?? null;
  const handleRoleDirtyChange = useCallback(
    (dirty: boolean) => {
      if (selectedRole) setRoleDirty(selectedRole, dirty);
    },
    [selectedRole, setRoleDirty],
  );

  const loadRoleAudit = useCallback(
    async (role: string) => {
      if (selectedRoleRef.current !== role) return;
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
      setDirtyRoles((current) => {
        if (next === null || !(next in current)) return current;
        const copy = { ...current };
        delete copy[next];
        return copy;
      });
      setRuntimeDirty(false);
      setSupervisorDirty(false);
      setConfirmRefresh(false);
      setPendingRole(null);
      setProbes({});
      setRuntimeError(null);
      setRuntimeNotice(null);
      setRuntimeStale(false);
      setSupervisorError(null);
      setSupervisorNotice(null);
      setSupervisorStale(false);
      setAuditRefreshToken((value) => value + 1);
      setReloadNonce((value) => value + 1);
      setPolicyReloadNonce((value) => value + 1);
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
    if (initialLoadRef.current) return;
    initialLoadRef.current = true;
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
    if (updated.role === "operation_manager") {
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

  const applyReviewerOverride = useCallback(
    (override: ReviewerRouteOverride) => {
      setRoles((current) =>
        sortRoles(
          current.map((role) =>
            role.role === "reviewer"
              ? {
                  ...role,
                  reviewerSpecializationOverrides: [
                    ...(role.reviewerSpecializationOverrides ?? []).filter(
                      (entry) =>
                        entry.specialization !== override.specialization,
                    ),
                    override,
                  ],
                }
              : role,
          ),
        ),
      );
    },
    [],
  );

  const clearReviewerOverrideState = useCallback(
    (specialization: ReviewerSpecialization) => {
      setRoles((current) =>
        sortRoles(
          current.map((role) =>
            role.role === "reviewer"
              ? {
                  ...role,
                  reviewerSpecializationOverrides: (
                    role.reviewerSpecializationOverrides ?? []
                  ).filter((entry) => entry.specialization !== specialization),
                }
              : role,
          ),
        ),
      );
    },
    [],
  );

  const refreshRoles = useCallback(async () => {
    if (refreshingRef.current) return;
    refreshingRef.current = true;
    setRefreshing(true);
    try {
      const response = await coreApi.listAgentRoles();
      const sorted = sortRoles(response.roles);
      setRoles(sorted);
      const operationManager = sorted.find(
        (role) => role.role === "operation_manager",
      );
      if (operationManager) {
        setPolicies((current) =>
          current
            ? {
                ...current,
                supervisor: {
                  ...current.supervisor,
                  route: operationManager,
                },
              }
            : current,
        );
      }
      const current = selectedRoleRef.current;
      const next =
        current && sorted.some((role) => role.role === current)
          ? current
          : (sorted[0]?.role ?? null);
      selectedRoleRef.current = next;
      setSelectedRole(next);
      setLoadError(null);
    } catch (cause) {
      setLoadError(errorText(cause, t));
    } finally {
      refreshingRef.current = false;
      setRefreshing(false);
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
    setProbes((current) => {
      if (!(role in current)) return current;
      const next = { ...current };
      delete next[role];
      return next;
    });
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
      setRoleDirty(updated.role, false);
      settleRoleFeedback(updated.role, {
        busy: false,
        error: null,
        stale: false,
        notice: t("agentRoles.editor.saved", {
          revision: updated.revision,
        }),
      });
      if (selectedRoleRef.current === updated.role) {
        void loadRoleAudit(updated.role);
      }
    } catch (cause) {
      settleRoleFeedback(view.role, {
        busy: false,
        error: errorText(cause, t),
        stale: cause instanceof CoreApiError && cause.status === 409,
      });
    }
  }

  async function saveReviewerOverride(
    specialization: ReviewerSpecialization,
    input: ReviewerRouteOverrideInput,
  ): Promise<ReviewerRouteOverride> {
    const updated = await coreApi.updateAgentReviewerRouteOverride(
      specialization,
      input,
    );
    applyReviewerOverride(updated);
    return updated;
  }

  async function clearReviewerOverride(
    specialization: ReviewerSpecialization,
    expectedRevision: number,
  ): Promise<void> {
    await coreApi.clearAgentReviewerRouteOverride(
      specialization,
      expectedRevision,
    );
    clearReviewerOverrideState(specialization);
  }

  async function resetRole(view: AgentRoleConfigView) {
    setRoleBusy(view.role);
    try {
      const updated = await coreApi.resetAgentRole(view.role);
      applyUpdatedRole(updated);
      invalidateProbe(updated.role);
      setRoleDirty(updated.role, false);
      settleRoleFeedback(updated.role, {
        busy: false,
        error: null,
        stale: false,
        notice: t("agentRoles.editor.resetDone", {
          revision: updated.revision,
        }),
      });
      if (selectedRoleRef.current === updated.role) {
        void loadRoleAudit(updated.role);
      }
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
      setRoleDirty(updated.role, false);
      settleRoleFeedback(updated.role, {
        busy: false,
        error: null,
        stale: false,
        notice: t("agentRoles.editor.reloaded", {
          revision: updated.revision,
        }),
      });
      if (selectedRoleRef.current === updated.role) {
        void loadRoleAudit(updated.role);
      }
    } catch (cause) {
      settleRoleFeedback(view.role, {
        busy: false,
        error: errorText(cause, t),
      });
    }
  }

  async function runProbe(view: AgentRoleConfigView) {
    if (Object.values(probes).some((entry) => entry.running)) return;
    if (roleDirty && view.role !== selectedRoleRef.current) {
      setPendingRole(view.role);
      return;
    }
    commitRoleSelection(view.role);
    const provider = view.effectiveRoute.provider;
    const model = view.effectiveRoute.model;
    setProbes((current) => ({
      ...current,
      [view.role]: {
        role: view.role,
        provider,
        model,
        running: true,
        result: null,
        error: null,
      },
    }));
    try {
      const result = await coreApi.probeAgentModelCapability(provider, model);
      setProbes((current) => ({
        ...current,
        [view.role]: {
          role: view.role,
          provider,
          model,
          running: false,
          result,
          error: null,
        },
      }));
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
      setProbes((current) => ({
        ...current,
        [view.role]: {
          role: view.role,
          provider,
          model,
          running: false,
          result: null,
          error: probeError(cause, t),
        },
      }));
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
      setRuntimeDirty(false);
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
      setRuntimeDirty(false);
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
      setSupervisorDirty(false);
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
      setSupervisorDirty(false);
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
      setRuntimeDirty(false);
      setSupervisorDirty(false);
      setPolicyReloadNonce((value) => value + 1);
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
    if (probingRole !== null || refreshing) return;
    if (roleDirty || runtimeDirty || supervisorDirty) {
      setConfirmRefresh(true);
      return;
    }
    void load();
  }

  function editSupervisorRoute() {
    if (roleDirty && selectedRoleRef.current !== "operation_manager") {
      setPendingRole("operation_manager");
      return;
    }
    commitRoleSelection("operation_manager");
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
  const selectedProbe = selected ? probes[selected.role] : undefined;
  const probeForSelected =
    selected !== null &&
    selected.capabilities !== null &&
    selectedProbe !== undefined &&
    selectedProbe.provider === selected.effectiveRoute.provider &&
    selectedProbe.model === selected.effectiveRoute.model &&
    (selectedProbe.result === null ||
      selectedProbe.result.capability.evidenceRef ===
        selected.capabilities.evidenceRef)
      ? selectedProbe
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
              date: lastLoadedAt ? formatTimestamp(lastLoadedAt, locale) : "—",
            })}
          </span>
          {refreshing && (
            <span className="muted" role="status">
              {t("agentRoles.refreshing")}
            </span>
          )}
          {(roleDirty || runtimeDirty || supervisorDirty) && (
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
              probingRole={probingRole}
              disabled={refreshing}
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
                onDirtyChange={handleRoleDirtyChange}
                onSaveReviewerOverride={saveReviewerOverride}
                onClearReviewerOverride={clearReviewerOverride}
                disabled={refreshing}
              />
            </div>
          )}
        </>
      )}

      {policies && (
        <>
          <RuntimePolicyEditor
            key={`runtime:${policies.runtime.revision}:${policyReloadNonce}`}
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
            onDirtyChange={setRuntimeDirty}
          />
          <SupervisorPolicyEditor
            key={`supervisor:${policies.supervisor.revision}:${policies.supervisor.route.revision}:${policyReloadNonce}`}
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
            onDirtyChange={setSupervisorDirty}
          />
        </>
      )}
    </div>
  );
}
