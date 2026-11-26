import { useEffect, useId, useMemo, useRef, useState } from "react";
import type {
  AgentConfigAuditEntry,
  AgentRuntimePolicy,
  AgentRuntimePolicyView,
  AgentSupervisorPolicy,
  AgentSupervisorPolicyView,
} from "../../coreApi";
import { formatTimestamp } from "../../format";
import { useI18n } from "../../i18n";
import { Badge } from "../ui/Badge";
import { Button } from "../ui/Button";
import { Checkbox, Input, Select } from "../ui/Field";
import { Panel } from "../ui/Surface";
import {
  AuditList,
  RoleBlockerList,
  RoleFieldMeta,
  VerificationBadge,
} from "./AgentRoleBadges";
import {
  RUNTIME_POLICY_LIMITS,
  type RuntimePolicyDraft,
  type RuntimePolicyErrors,
  runtimeDraftFromPolicy,
  runtimeDraftToPolicy,
  SUPERVISOR_POLICY_LIMITS,
  type SupervisorPolicyDraft,
  type SupervisorPolicyErrors,
  supervisorDraftFromPolicy,
  supervisorDraftToPolicy,
  validateRuntimeDraft,
  validateSupervisorDraft,
} from "./agentPolicyDraft";

export interface PolicyAuditState {
  entries: AgentConfigAuditEntry[] | null;
  error: string | null;
  loading: boolean;
}

export function RuntimePolicyEditor({
  view,
  busy,
  saveError,
  notice,
  staleRevision,
  audit,
  onSave,
  onReset,
  onReload,
  onRetryAudit,
  onDirtyChange,
}: {
  view: AgentRuntimePolicyView;
  busy: boolean;
  saveError: string | null;
  notice: string | null;
  staleRevision: boolean;
  audit: PolicyAuditState;
  onSave: (policy: AgentRuntimePolicy) => void;
  onReset: () => void;
  onReload: () => void;
  onRetryAudit: () => void;
  onDirtyChange: (dirty: boolean) => void;
}) {
  const { t, formatNumber } = useI18n();
  const initialDraft = useMemo(
    () => runtimeDraftFromPolicy(view.effectivePolicy),
    [view.effectivePolicy],
  );
  const [draft, setDraft] = useState<RuntimePolicyDraft>(initialDraft);
  const [errors, setErrors] = useState<RuntimePolicyErrors>({});
  const [confirmReset, setConfirmReset] = useState(false);
  const formRef = useRef<HTMLFormElement>(null);
  const dirty = JSON.stringify(draft) !== JSON.stringify(initialDraft);

  useEffect(() => {
    onDirtyChange(dirty);
    return () => onDirtyChange(false);
  }, [dirty, onDirtyChange]);

  function focusFirstError() {
    window.requestAnimationFrame(() => {
      formRef.current
        ?.querySelector<HTMLElement>('[aria-invalid="true"]')
        ?.focus();
    });
  }

  function update(patch: Partial<RuntimePolicyDraft>) {
    setDraft((current) => ({ ...current, ...patch }));
    setErrors({});
  }

  function submit(event: React.FormEvent) {
    event.preventDefault();
    const next = validateRuntimeDraft(draft, t);
    if (Object.keys(next).length > 0) {
      setErrors(next);
      focusFirstError();
      return;
    }
    onSave(runtimeDraftToPolicy(draft));
  }

  const policy = view.effectivePolicy;
  return (
    <Panel className="agent-policy-editor" data-testid="agent-runtime-policy">
      <div className="agent-role-editor-head">
        <div>
          <h2>{t("agentRoles.runtime.title")}</h2>
          <p className="muted">{t("agentRoles.runtime.description")}</p>
        </div>
        <div className="agent-role-badges">
          <Badge tone={view.isDefault ? "info" : "accent"}>
            {view.isDefault
              ? t("agentRoles.state.usingDefault")
              : t("agentRoles.state.override")}
          </Badge>
          <RoleFieldMeta source={view.source} />
          <Badge tone="neutral">
            {t("agentRoles.editor.revision", { revision: view.revision })}
          </Badge>
        </div>
      </div>

      <p className="muted">
        {t("agentRoles.policy.sourceNote", {
          source: view.source,
          revision: view.revision,
          date: formatTimestamp(view.currentUpdatedAt),
        })}
      </p>
      <p className="muted">
        {t("agentRoles.runtime.defaultNote", {
          revision: view.defaultRevision,
          date: formatTimestamp(view.defaultUpdatedAt),
        })}
      </p>

      {staleRevision && (
        <div className="ui-callout ui-callout--attention" role="alert">
          <p>{t("agentRoles.policy.stale")}</p>
          <Button size="sm" onClick={onReload} disabled={busy}>
            {t("agentRoles.editor.reload")}
          </Button>
        </div>
      )}
      {saveError && (
        <div className="ui-callout ui-callout--danger" role="alert">
          <p>{saveError}</p>
        </div>
      )}
      {notice && (
        <p className="notice" role="status">
          {notice}
        </p>
      )}

      <form
        ref={formRef}
        className="settings-form"
        onSubmit={submit}
        noValidate
      >
        <div className="agent-role-grid">
          <Input
            label={t("agentRoles.runtime.maxImplementerConcurrency")}
            value={draft.maxImplementerConcurrency}
            onChange={(event) =>
              update({ maxImplementerConcurrency: event.target.value })
            }
            help={t("agentRoles.runtime.maxImplementerConcurrencyHelp", {
              min: 1,
              max: RUNTIME_POLICY_LIMITS.maxImplementerConcurrency,
            })}
            error={errors.maxImplementerConcurrency}
            inputMode="numeric"
            autoComplete="off"
          />
          <Input
            label={t("agentRoles.runtime.maxReviewerConcurrency")}
            value={draft.maxReviewerConcurrency}
            onChange={(event) =>
              update({ maxReviewerConcurrency: event.target.value })
            }
            help={t("agentRoles.runtime.maxReviewerConcurrencyHelp", {
              min: 1,
              max: RUNTIME_POLICY_LIMITS.maxReviewerConcurrency,
            })}
            error={errors.maxReviewerConcurrency}
            inputMode="numeric"
            autoComplete="off"
          />
          <Input
            label={t("agentRoles.runtime.defaultTimeoutSeconds")}
            value={draft.defaultTimeoutSeconds}
            onChange={(event) =>
              update({ defaultTimeoutSeconds: event.target.value })
            }
            help={t("agentRoles.runtime.defaultTimeoutSecondsHelp", {
              min: 1,
              max: RUNTIME_POLICY_LIMITS.defaultTimeoutSeconds,
            })}
            error={errors.defaultTimeoutSeconds}
            inputMode="numeric"
            autoComplete="off"
          />
          <Input
            label={t("agentRoles.runtime.defaultMaxRetries")}
            value={draft.defaultMaxRetries}
            onChange={(event) =>
              update({ defaultMaxRetries: event.target.value })
            }
            help={t("agentRoles.runtime.defaultMaxRetriesHelp", {
              min: 0,
              max: RUNTIME_POLICY_LIMITS.defaultMaxRetries,
            })}
            error={errors.defaultMaxRetries}
            inputMode="numeric"
            autoComplete="off"
          />
          <Input
            label={t("agentRoles.runtime.handoffTtlSeconds")}
            value={draft.handoffTtlSeconds}
            onChange={(event) =>
              update({ handoffTtlSeconds: event.target.value })
            }
            help={t("agentRoles.runtime.handoffTtlSecondsHelp", {
              min: 1,
              max: RUNTIME_POLICY_LIMITS.handoffTtlSeconds,
            })}
            error={errors.handoffTtlSeconds}
            inputMode="numeric"
            autoComplete="off"
          />
          <Input
            label={t("agentRoles.runtime.noProgressThresholdPercent")}
            value={draft.noProgressThresholdPercent}
            onChange={(event) =>
              update({ noProgressThresholdPercent: event.target.value })
            }
            help={t("agentRoles.runtime.noProgressThresholdPercentHelp")}
            error={errors.noProgressThresholdPercent}
            inputMode="numeric"
            autoComplete="off"
          />
          <Select
            label={t("agentRoles.runtime.fallbackMode")}
            value={draft.fallbackMode}
            onChange={(event) =>
              update({
                fallbackMode: event.target.value as
                  | "FAIL_CLOSED"
                  | "PER_ROLE_DECLARED",
              })
            }
            help={t("agentRoles.runtime.fallbackModeHelp")}
          >
            <option value="FAIL_CLOSED">
              {t("agentRoles.fallback.failClosed")}
            </option>
            <option value="PER_ROLE_DECLARED">
              {t("agentRoles.fallback.perRoleDeclared")}
            </option>
          </Select>
        </div>

        <div className="ui-callout ui-callout--info">
          <p>{t("agentRoles.runtime.livenessNote")}</p>
        </div>

        <div className="row">
          <Button type="submit" variant="primary" busy={busy} disabled={busy}>
            {busy ? t("agentRoles.editor.saving") : t("agentRoles.editor.save")}
          </Button>
          <Button
            type="button"
            variant="danger"
            disabled={busy || view.isDefault}
            onClick={() => setConfirmReset(true)}
          >
            {t("agentRoles.editor.reset")}
          </Button>
          <span className="muted">
            {view.isDefault
              ? t("agentRoles.editor.resetUnavailable")
              : t("agentRoles.editor.resetHelp")}
          </span>
        </div>
      </form>

      {confirmReset && (
        <div className="ui-callout ui-callout--danger" role="alert">
          <p>
            {t("agentRoles.runtime.confirmReset", {
              revision: view.defaultRevision,
            })}
          </p>
          <div className="row">
            <Button
              type="button"
              variant="danger"
              disabled={busy}
              onClick={() => {
                setConfirmReset(false);
                onReset();
              }}
            >
              {t("agentRoles.editor.confirmResetAction")}
            </Button>
            <Button
              type="button"
              disabled={busy}
              onClick={() => setConfirmReset(false)}
            >
              {t("common.cancel")}
            </Button>
          </div>
        </div>
      )}

      <details className="agent-role-defaults">
        <summary>{t("agentRoles.runtime.defaultValues")}</summary>
        <dl className="agent-role-facts">
          <div>
            <dt>{t("agentRoles.runtime.maxImplementerConcurrency")}</dt>
            <dd>
              {formatNumber(view.defaultPolicy.maxImplementerConcurrency)}
            </dd>
          </div>
          <div>
            <dt>{t("agentRoles.runtime.maxReviewerConcurrency")}</dt>
            <dd>{formatNumber(view.defaultPolicy.maxReviewerConcurrency)}</dd>
          </div>
          <div>
            <dt>{t("agentRoles.runtime.defaultTimeoutSeconds")}</dt>
            <dd>{formatNumber(view.defaultPolicy.defaultTimeoutSeconds)}</dd>
          </div>
          <div>
            <dt>{t("agentRoles.runtime.defaultMaxRetries")}</dt>
            <dd>{formatNumber(view.defaultPolicy.defaultMaxRetries)}</dd>
          </div>
          <div>
            <dt>{t("agentRoles.runtime.handoffTtlSeconds")}</dt>
            <dd>{formatNumber(view.defaultPolicy.handoffTtlSeconds)}</dd>
          </div>
          <div>
            <dt>{t("agentRoles.runtime.noProgressThresholdPercent")}</dt>
            <dd>
              {formatNumber(view.defaultPolicy.noProgressThresholdPercent)}
            </dd>
          </div>
          <div>
            <dt>{t("agentRoles.runtime.fallbackMode")}</dt>
            <dd>
              {view.defaultPolicy.fallbackMode === "FAIL_CLOSED"
                ? t("agentRoles.fallback.failClosed")
                : t("agentRoles.fallback.perRoleDeclared")}
            </dd>
          </div>
        </dl>
        <p className="muted">
          {t("agentRoles.runtime.effectiveValues", {
            maxImplementerConcurrency: formatNumber(
              policy.maxImplementerConcurrency,
            ),
            maxReviewerConcurrency: formatNumber(policy.maxReviewerConcurrency),
            defaultTimeoutSeconds: formatNumber(policy.defaultTimeoutSeconds),
            defaultMaxRetries: formatNumber(policy.defaultMaxRetries),
            handoffTtlSeconds: formatNumber(policy.handoffTtlSeconds),
            noProgressThresholdPercent: formatNumber(
              policy.noProgressThresholdPercent,
            ),
            fallbackMode: policy.fallbackMode,
          })}
        </p>
      </details>

      <AuditList
        title={t("agentRoles.audit.runtimeTitle")}
        entries={audit.entries}
        error={audit.error}
        loading={audit.loading}
        onRetry={onRetryAudit}
      />
    </Panel>
  );
}

function optionalThresholdValue(
  enabled: boolean,
  value: string,
): number | string {
  return enabled ? value : "";
}

export function SupervisorPolicyEditor({
  view,
  busy,
  saveError,
  notice,
  staleRevision,
  audit,
  onSave,
  onReset,
  onReload,
  onRetryAudit,
  onEditRoute,
  onDirtyChange,
}: {
  view: AgentSupervisorPolicyView;
  busy: boolean;
  saveError: string | null;
  notice: string | null;
  staleRevision: boolean;
  audit: PolicyAuditState;
  onSave: (policy: AgentSupervisorPolicy) => void;
  onReset: () => void;
  onReload: () => void;
  onRetryAudit: () => void;
  onEditRoute: () => void;
  onDirtyChange: (dirty: boolean) => void;
}) {
  const { t, formatNumber } = useI18n();
  const initialDraft = useMemo(
    () => supervisorDraftFromPolicy(view.effectivePolicy),
    [view.effectivePolicy],
  );
  const [draft, setDraft] = useState<SupervisorPolicyDraft>(initialDraft);
  const [errors, setErrors] = useState<SupervisorPolicyErrors>({});
  const [confirmReset, setConfirmReset] = useState(false);
  const [confirmEnable, setConfirmEnable] = useState(false);
  const formRef = useRef<HTMLFormElement>(null);
  const id = useId();
  const effective = view.effectivePolicy;
  const dirty = JSON.stringify(draft) !== JSON.stringify(initialDraft);

  useEffect(() => {
    onDirtyChange(dirty);
    return () => onDirtyChange(false);
  }, [dirty, onDirtyChange]);

  function focusFirstError(next: SupervisorPolicyErrors) {
    window.requestAnimationFrame(() => {
      const invalid = formRef.current?.querySelector<HTMLElement>(
        '[aria-invalid="true"]',
      );
      if (invalid) {
        invalid.focus();
      } else if (next.triggers) {
        document.getElementById(`${id}-enabled`)?.focus();
      } else if (next.route) {
        document.getElementById(`${id}-edit-route`)?.focus();
      }
    });
  }

  function update(patch: Partial<SupervisorPolicyDraft>) {
    setDraft((current) => ({ ...current, ...patch }));
    setErrors({});
    setConfirmEnable(false);
  }

  function submit(event: React.FormEvent) {
    event.preventDefault();
    if (confirmEnable) return;
    const next = validateSupervisorDraft(draft, view, t);
    if (Object.keys(next).length > 0) {
      setErrors(next);
      focusFirstError(next);
      return;
    }
    if (draft.enabled && !effective.enabled) {
      setConfirmEnable(true);
      return;
    }
    onSave(supervisorDraftToPolicy(draft));
  }

  const route = view.route;
  return (
    <Panel
      className="agent-policy-editor"
      data-testid="agent-supervisor-policy"
    >
      <div className="agent-role-editor-head">
        <div>
          <h2>{t("agentRoles.supervisor.title")}</h2>
          <p className="muted">{t("agentRoles.supervisor.description")}</p>
        </div>
        <div className="agent-role-badges">
          <Badge tone={view.isDefault ? "info" : "accent"}>
            {view.isDefault
              ? t("agentRoles.state.usingDefault")
              : t("agentRoles.state.override")}
          </Badge>
          <RoleFieldMeta source={view.source} />
          <Badge tone="neutral">
            {t("agentRoles.editor.revision", { revision: view.revision })}
          </Badge>
        </div>
      </div>

      <p className="muted">
        {t("agentRoles.policy.sourceNote", {
          source: view.source,
          revision: view.revision,
          date: formatTimestamp(view.currentUpdatedAt),
        })}
      </p>
      <p className="muted">
        {t("agentRoles.supervisor.defaultNote", {
          revision: view.defaultRevision,
          date: formatTimestamp(view.defaultUpdatedAt),
        })}
      </p>

      <section
        className="agent-supervisor-route"
        aria-label={t("agentRoles.supervisor.routeAria")}
      >
        <div className="section-heading">
          <div>
            <h3>{t("agentRoles.supervisor.route")}</h3>
            <p className="muted">
              <code>{route.role}</code> ·{" "}
              {t("agentRoles.editor.revision", {
                revision: route.revision,
              })}
            </p>
          </div>
          <div className="agent-role-badges">
            <Badge tone={route.executable ? "success" : "attention"}>
              {route.executable
                ? t("agentRoles.state.executable")
                : t("agentRoles.state.blocked")}
            </Badge>
            {route.capabilities && (
              <VerificationBadge state={route.capabilities.verificationState} />
            )}
          </div>
        </div>
        <p className="muted">
          {t("agentRoles.supervisor.routeDetail", {
            provider: route.effectiveRoute.provider || "—",
            model: route.effectiveRoute.model || "—",
            thinking: route.effectiveRoute.thinking,
          })}
        </p>
        <div className="row">
          <Button
            id={`${id}-edit-route`}
            size="sm"
            onClick={onEditRoute}
            disabled={busy}
          >
            {t("agentRoles.supervisor.editRoute")}
          </Button>
        </div>
        <RoleBlockerList blockers={route.blockers} />
        {errors.route && (
          <p className="ui-field-error" role="alert">
            {errors.route}
          </p>
        )}
      </section>

      {staleRevision && (
        <div className="ui-callout ui-callout--attention" role="alert">
          <p>{t("agentRoles.policy.stale")}</p>
          <Button size="sm" onClick={onReload} disabled={busy}>
            {t("agentRoles.editor.reload")}
          </Button>
        </div>
      )}
      {saveError && (
        <div className="ui-callout ui-callout--danger" role="alert">
          <p>{saveError}</p>
        </div>
      )}
      {notice && (
        <p className="notice" role="status">
          {notice}
        </p>
      )}

      <form
        ref={formRef}
        className="settings-form"
        onSubmit={submit}
        noValidate
      >
        <div className="agent-supervisor-toggle">
          <Checkbox
            id={`${id}-enabled`}
            aria-describedby={`${id}-enabled-help`}
            label={t("agentRoles.supervisor.enabled")}
            checked={draft.enabled}
            onChange={(event) => update({ enabled: event.target.checked })}
          />
          <p className="muted" id={`${id}-enabled-help`}>
            {t("agentRoles.supervisor.enabledHelp")}
          </p>
        </div>

        <fieldset className="agent-role-fields">
          <legend>{t("agentRoles.supervisor.triggers")}</legend>
          <p className="muted">{t("agentRoles.supervisor.triggersHelp")}</p>
          {errors.triggers && (
            <p className="ui-field-error" role="alert">
              {errors.triggers}
            </p>
          )}
          <div className="agent-supervisor-triggers">
            <Checkbox
              label={t("agentRoles.supervisor.stageTransition")}
              checked={draft.stageTransition}
              onChange={(event) =>
                update({ stageTransition: event.target.checked })
              }
            />
            <Checkbox
              label={t("agentRoles.supervisor.reviewerBlocked")}
              checked={draft.reviewerBlocked}
              onChange={(event) =>
                update({ reviewerBlocked: event.target.checked })
              }
            />
            <Checkbox
              label={t("agentRoles.supervisor.riskChange")}
              checked={draft.riskChange}
              onChange={(event) => update({ riskChange: event.target.checked })}
            />
            <Checkbox
              label={t("agentRoles.supervisor.specAmbiguity")}
              checked={draft.specAmbiguity}
              onChange={(event) =>
                update({ specAmbiguity: event.target.checked })
              }
            />
            <Checkbox
              label={t("agentRoles.supervisor.ownerMessage")}
              checked={draft.ownerMessage}
              onChange={(event) =>
                update({ ownerMessage: event.target.checked })
              }
            />
            <div className="agent-supervisor-trigger">
              <Checkbox
                label={t("agentRoles.supervisor.failedAttempts")}
                checked={draft.failedAttemptsEnabled}
                onChange={(event) =>
                  update({ failedAttemptsEnabled: event.target.checked })
                }
              />
              <Input
                label={t("agentRoles.supervisor.failedAttemptsThreshold")}
                value={optionalThresholdValue(
                  draft.failedAttemptsEnabled,
                  draft.failedAttemptsThreshold,
                )}
                onChange={(event) =>
                  update({ failedAttemptsThreshold: event.target.value })
                }
                disabled={!draft.failedAttemptsEnabled}
                error={errors.failedAttemptsThreshold}
                inputMode="numeric"
                autoComplete="off"
                help={t("agentRoles.supervisor.thresholdHelp", {
                  max: SUPERVISOR_POLICY_LIMITS.triggerThreshold,
                })}
              />
            </div>
            <div className="agent-supervisor-trigger">
              <Checkbox
                label={t("agentRoles.supervisor.repairThreshold")}
                checked={draft.repairEnabled}
                onChange={(event) =>
                  update({ repairEnabled: event.target.checked })
                }
              />
              <Input
                label={t("agentRoles.supervisor.repairThresholdValue")}
                value={optionalThresholdValue(
                  draft.repairEnabled,
                  draft.repairThreshold,
                )}
                onChange={(event) =>
                  update({ repairThreshold: event.target.value })
                }
                disabled={!draft.repairEnabled}
                error={errors.repairThreshold}
                inputMode="numeric"
                autoComplete="off"
                help={t("agentRoles.supervisor.thresholdHelp", {
                  max: SUPERVISOR_POLICY_LIMITS.triggerThreshold,
                })}
              />
            </div>
            <div className="agent-supervisor-trigger">
              <Checkbox
                label={t("agentRoles.supervisor.noProgressPercent")}
                checked={draft.noProgressEnabled}
                onChange={(event) =>
                  update({ noProgressEnabled: event.target.checked })
                }
              />
              <Input
                label={t("agentRoles.supervisor.noProgressPercentValue")}
                value={optionalThresholdValue(
                  draft.noProgressEnabled,
                  draft.noProgressPercent,
                )}
                onChange={(event) =>
                  update({ noProgressPercent: event.target.value })
                }
                disabled={!draft.noProgressEnabled}
                error={errors.noProgressPercent}
                inputMode="numeric"
                autoComplete="off"
                help={t("agentRoles.supervisor.thresholdHelp", {
                  max: SUPERVISOR_POLICY_LIMITS.triggerThreshold,
                })}
              />
            </div>
            <div className="agent-supervisor-trigger">
              <Input
                label={t("agentRoles.supervisor.noProgressDiagnoseAfter")}
                value={draft.noProgressDiagnoseAfterCheckpoints}
                onChange={(event) =>
                  update({
                    noProgressDiagnoseAfterCheckpoints: event.target.value,
                  })
                }
                error={errors.noProgressDiagnoseAfterCheckpoints}
                inputMode="numeric"
                autoComplete="off"
                help={t("agentRoles.supervisor.noProgressDiagnoseAfterHelp", {
                  max: SUPERVISOR_POLICY_LIMITS.triggerThreshold,
                })}
              />
            </div>
            <div className="agent-supervisor-trigger">
              <Input
                label={t("agentRoles.supervisor.budgetWarningPercent")}
                value={draft.budgetWarningPercent}
                onChange={(event) =>
                  update({ budgetWarningPercent: event.target.value })
                }
                error={errors.budgetWarningPercent}
                inputMode="numeric"
                autoComplete="off"
                help={t("agentRoles.supervisor.budgetWarningPercentHelp")}
              />
            </div>
            <div className="agent-supervisor-trigger">
              <Checkbox
                label={t("agentRoles.supervisor.providerFailureThreshold")}
                checked={draft.providerFailureEnabled}
                onChange={(event) =>
                  update({ providerFailureEnabled: event.target.checked })
                }
              />
              <Input
                label={t("agentRoles.supervisor.providerFailureThresholdValue")}
                value={optionalThresholdValue(
                  draft.providerFailureEnabled,
                  draft.providerFailureThreshold,
                )}
                onChange={(event) =>
                  update({ providerFailureThreshold: event.target.value })
                }
                disabled={!draft.providerFailureEnabled}
                error={errors.providerFailureThreshold}
                inputMode="numeric"
                autoComplete="off"
                help={t("agentRoles.supervisor.thresholdHelp", {
                  max: SUPERVISOR_POLICY_LIMITS.triggerThreshold,
                })}
              />
            </div>
          </div>
        </fieldset>

        <fieldset className="agent-role-fields">
          <legend>{t("agentRoles.supervisor.intervention")}</legend>
          <div className="agent-role-grid">
            <Input
              label={t("agentRoles.supervisor.maxInterventions")}
              value={draft.maxInterventionsPerCampaign}
              onChange={(event) =>
                update({ maxInterventionsPerCampaign: event.target.value })
              }
              help={t("agentRoles.supervisor.maxInterventionsHelp", {
                max: SUPERVISOR_POLICY_LIMITS.maxInterventionsPerCampaign,
              })}
              error={errors.maxInterventionsPerCampaign}
              inputMode="numeric"
              autoComplete="off"
            />
            <Select
              label={t("agentRoles.supervisor.interventionMode")}
              value={draft.interventionMode}
              onChange={(event) =>
                update({
                  interventionMode: event.target.value as
                    | "PROPOSAL_ONLY"
                    | "PROPOSAL_WITH_BOUNDED_PAUSE",
                })
              }
              help={t("agentRoles.supervisor.interventionModeHelp")}
              error={errors.interventionMode}
            >
              <option value="PROPOSAL_ONLY">
                {t("agentRoles.supervisor.proposalOnly")}
              </option>
              <option value="PROPOSAL_WITH_BOUNDED_PAUSE">
                {t("agentRoles.supervisor.boundedPause")}
              </option>
            </Select>
            <Input
              label={t("agentRoles.supervisor.cooldown")}
              value={draft.cooldownSeconds}
              onChange={(event) =>
                update({ cooldownSeconds: event.target.value })
              }
              help={t("agentRoles.supervisor.cooldownHelp", {
                max: SUPERVISOR_POLICY_LIMITS.cooldownSeconds,
              })}
              error={errors.cooldownSeconds}
              inputMode="numeric"
              autoComplete="off"
            />
          </div>
          <Checkbox
            label={t("agentRoles.supervisor.escalate")}
            checked={draft.escalateToOwner}
            onChange={(event) =>
              update({ escalateToOwner: event.target.checked })
            }
          />
        </fieldset>

        <div className="ui-callout ui-callout--info">
          <p>{t("agentRoles.supervisor.authorityNote")}</p>
        </div>

        {confirmEnable && (
          <div className="ui-callout ui-callout--danger" role="alert">
            <p>{t("agentRoles.supervisor.confirmEnable")}</p>
            <div className="row">
              <Button
                type="button"
                variant="danger"
                disabled={busy}
                onClick={() => {
                  setConfirmEnable(false);
                  onSave(supervisorDraftToPolicy(draft));
                }}
              >
                {t("agentRoles.supervisor.confirmEnableAction")}
              </Button>
              <Button
                type="button"
                disabled={busy}
                onClick={() => setConfirmEnable(false)}
              >
                {t("common.cancel")}
              </Button>
            </div>
          </div>
        )}

        <div className="row">
          <Button type="submit" variant="primary" busy={busy} disabled={busy}>
            {busy ? t("agentRoles.editor.saving") : t("agentRoles.editor.save")}
          </Button>
          <Button
            type="button"
            variant="danger"
            disabled={busy || view.isDefault}
            onClick={() => setConfirmReset(true)}
          >
            {t("agentRoles.editor.reset")}
          </Button>
          <span className="muted">
            {view.isDefault
              ? t("agentRoles.editor.resetUnavailable")
              : t("agentRoles.editor.resetHelp")}
          </span>
        </div>
      </form>

      {confirmReset && (
        <div className="ui-callout ui-callout--danger" role="alert">
          <p>
            {t("agentRoles.supervisor.confirmReset", {
              revision: view.defaultRevision,
            })}
          </p>
          <div className="row">
            <Button
              type="button"
              variant="danger"
              disabled={busy}
              onClick={() => {
                setConfirmReset(false);
                onReset();
              }}
            >
              {t("agentRoles.editor.confirmResetAction")}
            </Button>
            <Button
              type="button"
              disabled={busy}
              onClick={() => setConfirmReset(false)}
            >
              {t("common.cancel")}
            </Button>
          </div>
        </div>
      )}

      <details className="agent-role-defaults">
        <summary>{t("agentRoles.supervisor.defaultValues")}</summary>
        <dl className="agent-role-facts">
          <div>
            <dt>{t("agentRoles.supervisor.enabled")}</dt>
            <dd>
              {view.defaultPolicy.enabled ? t("common.yes") : t("common.no")}
            </dd>
          </div>
          <div>
            <dt>{t("agentRoles.supervisor.triggers")}</dt>
            <dd>
              {t("agentRoles.supervisor.defaultTriggers", {
                stageTransition: view.defaultPolicy.triggers.stageTransition
                  ? t("common.yes")
                  : t("common.no"),
                failedAttempts:
                  view.defaultPolicy.triggers.failedAttemptsThreshold ?? "—",
                repair: view.defaultPolicy.triggers.repairThreshold ?? "—",
                noProgress:
                  view.defaultPolicy.triggers.noProgressPercent ?? "—",
                reviewerBlocked: view.defaultPolicy.triggers.reviewerBlocked
                  ? t("common.yes")
                  : t("common.no"),
              })}
            </dd>
          </div>
          <div>
            <dt>{t("agentRoles.supervisor.defaultTriggersExtended")}</dt>
            <dd>
              {t("agentRoles.supervisor.defaultTriggersExtra", {
                riskChange: view.defaultPolicy.triggers.riskChange
                  ? t("common.yes")
                  : t("common.no"),
                specAmbiguity: view.defaultPolicy.triggers.specAmbiguity
                  ? t("common.yes")
                  : t("common.no"),
                ownerMessage: view.defaultPolicy.triggers.ownerMessage
                  ? t("common.yes")
                  : t("common.no"),
                budgetWarning: view.defaultPolicy.triggers.budgetWarningPercent,
                providerFailure:
                  view.defaultPolicy.triggers.providerFailureThreshold ?? "—",
                diagnoseAfter:
                  view.defaultPolicy.triggers
                    .noProgressDiagnoseAfterCheckpoints,
              })}
            </dd>
          </div>
          <div>
            <dt>{t("agentRoles.supervisor.maxInterventions")}</dt>
            <dd>
              {formatNumber(view.defaultPolicy.maxInterventionsPerCampaign)}
            </dd>
          </div>
          <div>
            <dt>{t("agentRoles.supervisor.interventionMode")}</dt>
            <dd>
              {view.defaultPolicy.interventionMode === "PROPOSAL_ONLY"
                ? t("agentRoles.supervisor.proposalOnly")
                : t("agentRoles.supervisor.boundedPause")}
            </dd>
          </div>
          <div>
            <dt>{t("agentRoles.supervisor.cooldown")}</dt>
            <dd>{formatNumber(view.defaultPolicy.cooldownSeconds)}</dd>
          </div>
          <div>
            <dt>{t("agentRoles.supervisor.escalate")}</dt>
            <dd>
              {view.defaultPolicy.escalateToOwner
                ? t("common.yes")
                : t("common.no")}
            </dd>
          </div>
        </dl>
      </details>

      <AuditList
        title={t("agentRoles.audit.supervisorTitle")}
        entries={audit.entries}
        error={audit.error}
        loading={audit.loading}
        onRetry={onRetryAudit}
      />
    </Panel>
  );
}
