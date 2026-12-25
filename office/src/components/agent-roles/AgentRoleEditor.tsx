import {
  type ReactNode,
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
} from "react";
import type {
  AgentCapabilityProbeResult,
  AgentConfigAuditEntry,
  AgentModelCapabilities,
  AgentRoleConfigView,
  AgentRoleRouteInput,
  AgentThinking,
  ReviewerRouteOverride,
  ReviewerRouteOverrideInput,
  ReviewerSpecialization,
} from "../../coreApi";
import { formatTimestamp } from "../../format";
import { useI18n } from "../../i18n";
import { Badge } from "../ui/Badge";
import { Button } from "../ui/Button";
import { Checkbox, Input, Select } from "../ui/Field";
import { Panel } from "../ui/Surface";
import { AuditList, RoleBlockerList, RoleFieldMeta } from "./AgentRoleBadges";
import {
  type AgentRoleDraft,
  type AgentRoleField,
  type AgentRoleFieldErrors,
  roleDraftFromRoute,
  roleDraftToInput,
  THINKING_OPTIONS,
  validateAgentRoleDraft,
} from "./agentRoleDraft";
import {
  CapabilityProbePanel,
  type ProbeErrorView,
} from "./CapabilityProbePanel";
import { ReviewerOverrides } from "./ReviewerOverrides";

function unique(values: string[]): string[] {
  return [...new Set(values.filter((value) => value !== ""))];
}

export function AgentRoleEditor({
  role,
  capabilities,
  busy,
  saveError,
  notice,
  staleRevision,
  probe,
  audit,
  onSave,
  onReset,
  onReload,
  onProbe,
  onRetryAudit,
  onDirtyChange,
  onSaveReviewerOverride,
  onClearReviewerOverride,
  disabled,
}: {
  role: AgentRoleConfigView;
  capabilities: AgentModelCapabilities[];
  busy: boolean;
  saveError: string | null;
  notice: string | null;
  staleRevision: boolean;
  probe: {
    provider: string;
    model: string;
    running: boolean;
    result: AgentCapabilityProbeResult | null;
    error: ProbeErrorView | null;
  };
  audit: {
    entries: AgentConfigAuditEntry[] | null;
    error: string | null;
    loading: boolean;
  };
  onSave: (route: AgentRoleRouteInput) => void;
  onReset: () => void;
  onReload: () => void;
  onProbe: (provider: string, model: string) => void;
  onRetryAudit: () => void;
  onDirtyChange: (dirty: boolean) => void;
  onSaveReviewerOverride: (
    specialization: ReviewerSpecialization,
    input: ReviewerRouteOverrideInput,
  ) => Promise<ReviewerRouteOverride>;
  onClearReviewerOverride: (
    specialization: ReviewerSpecialization,
    expectedRevision: number,
  ) => Promise<void>;
  disabled: boolean;
}) {
  const { t, formatNumber, locale } = useI18n();
  const initialDraft = useMemo(
    () => roleDraftFromRoute(role.configuredRoute),
    [role.configuredRoute],
  );
  const [draft, setDraft] = useState<AgentRoleDraft>(initialDraft);
  const [errors, setErrors] = useState<AgentRoleFieldErrors>({});
  const [confirmReset, setConfirmReset] = useState(false);
  const [confirmDisable, setConfirmDisable] = useState(false);
  const [confirmReload, setConfirmReload] = useState(false);
  const formRef = useRef<HTMLFormElement>(null);
  const id = useId();
  const dirty = JSON.stringify(draft) !== JSON.stringify(initialDraft);

  useEffect(() => {
    onDirtyChange(dirty);
    return () => onDirtyChange(false);
  }, [dirty, onDirtyChange]);
  const effective = role.effectiveRoute;
  const sources = role.fieldSources;
  const draftProvider = draft.provider.trim();
  const draftModel = draft.model.trim();
  const draftCapability =
    capabilities.find(
      (entry) => entry.provider === draftProvider && entry.model === draftModel,
    ) ?? null;
  const draftProbeMatches =
    probe.provider === draftProvider && probe.model === draftModel;
  const draftProbe = {
    running: draftProbeMatches && probe.running,
    result: draftProbeMatches ? probe.result : null,
    error: draftProbeMatches ? probe.error : null,
  };

  const providers = unique([
    ...capabilities.map((entry) => entry.provider),
    role.configuredRoute.provider,
    role.defaultRoute.provider,
    role.configuredRoute.fallback?.provider ?? "",
  ]).sort();

  function modelsFor(provider: string, current: string): string[] {
    return unique([
      ...capabilities
        .filter((entry) => entry.provider === provider)
        .map((entry) => entry.model),
      current,
    ]).sort();
  }

  function update(patch: Partial<AgentRoleDraft>) {
    setDraft((current) => ({ ...current, ...patch }));
    setErrors({});
    setConfirmDisable(false);
  }

  function changeProvider(provider: string) {
    const models = modelsFor(provider, "");
    update({
      provider,
      model: models[0] ?? "",
    });
  }

  function changeFallbackProvider(provider: string) {
    const models = modelsFor(provider, "");
    update({
      fallbackProvider: provider,
      fallbackModel: models[0] ?? "",
    });
  }

  function meta(field: AgentRoleField, effectiveValue?: string): ReactNode {
    const source = sources[field === "fallback" ? "fallback" : field];
    if (source === undefined) return null;
    return (
      <RoleFieldMeta
        source={source}
        effective={
          effectiveValue === undefined
            ? undefined
            : t("agentRoles.editor.effectiveValue", { value: effectiveValue })
        }
      />
    );
  }

  function focusFirstError() {
    window.requestAnimationFrame(() => {
      formRef.current
        ?.querySelector<HTMLElement>('[aria-invalid="true"]')
        ?.focus();
    });
  }

  function validate(): AgentRoleRouteInput | null {
    const nextErrors = validateAgentRoleDraft(draft, capabilities, t);
    if (Object.keys(nextErrors).length > 0) {
      setErrors(nextErrors);
      focusFirstError();
      return null;
    }
    return roleDraftToInput(draft);
  }

  function submit(event: React.FormEvent) {
    event.preventDefault();
    if (confirmDisable) return;
    const input = validate();
    if (!input) return;
    if (!draft.enabled && role.configuredRoute.enabled) {
      setConfirmDisable(true);
      return;
    }
    onSave(input);
  }

  function confirmDisableAndSave() {
    const input = validate();
    if (!input) return;
    setConfirmDisable(false);
    onSave(input);
  }

  const enabledEffective = effective.enabled
    ? t("agentRoles.state.enabled")
    : t("agentRoles.state.disabled");
  const fallbackEffective =
    effective.fallback === null
      ? t("agentRoles.fallback.failClosed")
      : `${effective.fallback.provider}/${effective.fallback.model}/${effective.fallback.thinking}`;

  return (
    <Panel className="agent-role-editor" data-testid="agent-role-editor">
      <div className="agent-role-editor-head">
        <div>
          <h2>{role.definition.displayName}</h2>
          <p className="muted">
            <code>{role.role}</code> · {role.definition.roleClass} ·{" "}
            {t("agentRoles.editor.revision", { revision: role.revision })}
          </p>
        </div>
        <div className="agent-role-badges">
          <Badge tone={role.isDefault ? "info" : "accent"}>
            {role.isDefault
              ? t("agentRoles.state.usingDefault")
              : t("agentRoles.state.override")}
          </Badge>
          <Badge tone={role.executable ? "success" : "attention"}>
            {role.executable
              ? t("agentRoles.state.executable")
              : t("agentRoles.state.blocked")}
          </Badge>
          <RoleFieldMeta source={role.source} />
        </div>
      </div>

      <dl className="agent-role-meta">
        <div>
          <dt>{t("agentRoles.editor.currentUpdated")}</dt>
          <dd>{formatTimestamp(role.currentUpdatedAt, locale)}</dd>
        </div>
        <div>
          <dt>{t("agentRoles.editor.defaultRevision")}</dt>
          <dd>
            {role.defaultRevision} ·{" "}
            {formatTimestamp(role.defaultUpdatedAt, locale)}
          </dd>
        </div>
        <div>
          <dt>{t("agentRoles.editor.effectiveMaxConcurrency")}</dt>
          <dd>
            {formatNumber(role.effectiveMaxConcurrency)}{" "}
            <span className="muted">({role.concurrencyLimitSource})</span>
          </dd>
        </div>
      </dl>

      <RoleBlockerList blockers={role.blockers} />

      {role.role === "reviewer" && (
        <ReviewerOverrides
          role={role}
          capabilities={capabilities}
          disabled={disabled || busy}
          onSaveOverride={onSaveReviewerOverride}
          onClearOverride={onClearReviewerOverride}
        />
      )}

      {staleRevision && (
        <div className="ui-callout ui-callout--attention" role="alert">
          <p>{t("agentRoles.editor.stale")}</p>
          <Button
            size="sm"
            onClick={() => (dirty ? setConfirmReload(true) : onReload())}
            disabled={busy || disabled}
          >
            {t("agentRoles.editor.reload")}
          </Button>
        </div>
      )}
      {confirmReload && (
        <div className="ui-callout ui-callout--attention" role="alert">
          <p>{t("agentRoles.editor.confirmReload")}</p>
          <div className="row">
            <Button
              size="sm"
              variant="danger"
              disabled={busy || disabled}
              onClick={() => {
                setConfirmReload(false);
                onReload();
              }}
            >
              {t("agentRoles.editor.confirmReloadAction")}
            </Button>
            <Button
              size="sm"
              disabled={busy || disabled}
              onClick={() => setConfirmReload(false)}
            >
              {t("common.cancel")}
            </Button>
          </div>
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

      <section
        className="agent-role-definition"
        aria-label={t("agentRoles.definition.aria")}
      >
        <div className="section-heading">
          <h3>{t("agentRoles.definition.title")}</h3>
          <Badge tone="neutral">{t("agentRoles.definition.readOnly")}</Badge>
        </div>
        <p className="muted">{t("agentRoles.definition.description")}</p>
        <dl className="agent-role-facts">
          <div>
            <dt>{t("agentRoles.definition.class")}</dt>
            <dd>{role.definition.roleClass}</dd>
          </div>
          <div>
            <dt>{t("agentRoles.definition.readOnlyRole")}</dt>
            <dd>
              {role.definition.readOnly ? t("common.yes") : t("common.no")}
            </dd>
          </div>
          <div>
            <dt>{t("agentRoles.definition.writesArtifacts")}</dt>
            <dd>
              {role.definition.writesArtifacts
                ? t("common.yes")
                : t("common.no")}
            </dd>
          </div>
          <div>
            <dt>{t("agentRoles.definition.structuredOutput")}</dt>
            <dd>
              {role.definition.requiresStructuredOutput
                ? t("common.yes")
                : t("common.no")}
            </dd>
          </div>
          <div>
            <dt>{t("agentRoles.definition.toolCalls")}</dt>
            <dd>
              {role.definition.requiresToolCalls
                ? t("common.yes")
                : t("common.no")}
            </dd>
          </div>
          <div>
            <dt>{t("agentRoles.definition.allowedToolPacks")}</dt>
            <dd>{role.definition.allowedToolPacks.join(", ")}</dd>
          </div>
          <div>
            <dt>{t("agentRoles.definition.defaultToolPack")}</dt>
            <dd>{role.definition.defaultToolPack}</dd>
          </div>
        </dl>
      </section>

      <form
        ref={formRef}
        className="settings-form"
        onSubmit={submit}
        noValidate
      >
        <fieldset className="agent-role-fields" disabled={disabled || busy}>
          <legend>{t("agentRoles.editor.routeLegend")}</legend>
          <div className="agent-role-grid">
            <div className="ui-field">
              <span className="ui-field-label">
                {t("agentRoles.route.enabled")}
              </span>
              <Checkbox
                id={`${id}-enabled`}
                aria-describedby={`${id}-enabled-help`}
                label={
                  draft.enabled
                    ? t("agentRoles.state.enabled")
                    : t("agentRoles.state.disabled")
                }
                checked={draft.enabled}
                onChange={(event) => update({ enabled: event.target.checked })}
              />
              <span className="ui-field-help" id={`${id}-enabled-help`}>
                {t("agentRoles.route.enabledHelp")}
                {meta("enabled", enabledEffective)}
              </span>
              {errors.enabled && (
                <span className="ui-field-error" role="alert">
                  {errors.enabled}
                </span>
              )}
            </div>

            <Select
              label={t("agentRoles.route.provider")}
              value={draft.provider}
              onChange={(event) => changeProvider(event.target.value)}
              help={meta("provider", effective.provider || "—")}
              error={errors.provider}
            >
              <option value="">{t("agentRoles.route.selectProvider")}</option>
              {providers.map((provider) => (
                <option key={provider} value={provider}>
                  {provider}
                </option>
              ))}
            </Select>

            <Select
              label={t("agentRoles.route.model")}
              value={draft.model}
              onChange={(event) => update({ model: event.target.value })}
              help={meta("model", effective.model || "—")}
              error={errors.model}
            >
              <option value="">{t("agentRoles.route.selectModel")}</option>
              {modelsFor(draft.provider, draft.model).map((model) => (
                <option key={model} value={model}>
                  {model}
                </option>
              ))}
            </Select>

            <Select
              label={t("agentRoles.route.thinking")}
              value={draft.thinking}
              onChange={(event) =>
                update({ thinking: event.target.value as AgentThinking })
              }
              help={meta("thinking", effective.thinking)}
              error={errors.thinking}
            >
              {THINKING_OPTIONS.map((thinking) => (
                <option key={thinking} value={thinking}>
                  {t(`agentRoles.thinking.${thinking}`)}
                </option>
              ))}
            </Select>

            <Input
              label={t("agentRoles.route.baseUrl")}
              value={draft.baseUrl}
              onChange={(event) => update({ baseUrl: event.target.value })}
              help={meta("baseUrl", effective.baseUrl || "—")}
              error={errors.baseUrl}
              inputMode="url"
              autoComplete="off"
            />
          </div>
        </fieldset>

        <fieldset className="agent-role-fields" disabled={disabled || busy}>
          <legend>{t("agentRoles.editor.limitsLegend")}</legend>
          <p className="muted">{t("agentRoles.editor.limitsHelp")}</p>
          <div className="agent-role-grid">
            <Input
              label={t("agentRoles.route.maxInputTokens")}
              value={draft.maxInputTokens}
              onChange={(event) =>
                update({ maxInputTokens: event.target.value })
              }
              help={meta(
                "maxInputTokens",
                formatNumber(effective.maxInputTokens),
              )}
              error={errors.maxInputTokens}
              inputMode="numeric"
              autoComplete="off"
            />
            <Input
              label={t("agentRoles.route.maxOutputTokens")}
              value={draft.maxOutputTokens}
              onChange={(event) =>
                update({ maxOutputTokens: event.target.value })
              }
              help={meta(
                "maxOutputTokens",
                formatNumber(effective.maxOutputTokens),
              )}
              error={errors.maxOutputTokens}
              inputMode="numeric"
              autoComplete="off"
            />
            <Input
              label={t("agentRoles.route.timeoutSeconds")}
              value={draft.timeoutSeconds}
              onChange={(event) =>
                update({ timeoutSeconds: event.target.value })
              }
              help={meta("timeoutSeconds", String(effective.timeoutSeconds))}
              error={errors.timeoutSeconds}
              inputMode="numeric"
              autoComplete="off"
            />
            <Input
              label={t("agentRoles.route.maxRetries")}
              value={draft.maxRetries}
              onChange={(event) => update({ maxRetries: event.target.value })}
              help={meta("maxRetries", String(effective.maxRetries))}
              error={errors.maxRetries}
              inputMode="numeric"
              autoComplete="off"
            />
            <Input
              label={t("agentRoles.route.maxConcurrency")}
              value={draft.maxConcurrency}
              onChange={(event) =>
                update({ maxConcurrency: event.target.value })
              }
              help={meta(
                "maxConcurrency",
                `${formatNumber(effective.maxConcurrency)} · ${t(
                  "agentRoles.editor.effectiveMaxConcurrency",
                )}: ${formatNumber(role.effectiveMaxConcurrency)} (${role.concurrencyLimitSource})`,
              )}
              error={errors.maxConcurrency}
              inputMode="numeric"
              autoComplete="off"
            />
          </div>
        </fieldset>

        <fieldset className="agent-role-fields" disabled={disabled || busy}>
          <legend>{t("agentRoles.editor.fallbackLegend")}</legend>
          <div className="agent-role-grid">
            <Select
              label={t("agentRoles.fallback.policy")}
              value={draft.fallbackPolicy}
              onChange={(event) =>
                update({
                  fallbackPolicy: event.target.value as
                    | "FAIL_CLOSED"
                    | "DECLARED_ROUTE",
                })
              }
              help={meta("fallbackPolicy", fallbackEffective)}
              error={errors.fallback}
            >
              <option value="FAIL_CLOSED">
                {t("agentRoles.fallback.failClosed")}
              </option>
              <option value="DECLARED_ROUTE">
                {t("agentRoles.fallback.declared")}
              </option>
            </Select>
            {draft.fallbackPolicy === "DECLARED_ROUTE" && (
              <>
                <Select
                  label={t("agentRoles.fallback.provider")}
                  value={draft.fallbackProvider}
                  onChange={(event) =>
                    changeFallbackProvider(event.target.value)
                  }
                  help={meta("fallback", effective.fallback?.provider ?? "—")}
                >
                  <option value="">
                    {t("agentRoles.route.selectProvider")}
                  </option>
                  {providers.map((provider) => (
                    <option key={provider} value={provider}>
                      {provider}
                    </option>
                  ))}
                </Select>
                <Select
                  label={t("agentRoles.fallback.model")}
                  value={draft.fallbackModel}
                  onChange={(event) =>
                    update({ fallbackModel: event.target.value })
                  }
                  help={meta("fallback", effective.fallback?.model ?? "—")}
                >
                  <option value="">{t("agentRoles.route.selectModel")}</option>
                  {modelsFor(draft.fallbackProvider, draft.fallbackModel).map(
                    (model) => (
                      <option key={model} value={model}>
                        {model}
                      </option>
                    ),
                  )}
                </Select>
                <Select
                  label={t("agentRoles.fallback.thinking")}
                  value={draft.fallbackThinking}
                  onChange={(event) =>
                    update({
                      fallbackThinking: event.target.value as AgentThinking,
                    })
                  }
                  help={meta("fallback", effective.fallback?.thinking ?? "—")}
                >
                  {THINKING_OPTIONS.map((thinking) => (
                    <option key={thinking} value={thinking}>
                      {t(`agentRoles.thinking.${thinking}`)}
                    </option>
                  ))}
                </Select>
              </>
            )}
          </div>
        </fieldset>

        <div className="agent-role-toolpack">
          <div>
            <h3>{t("agentRoles.editor.toolPack")}</h3>
            <p className="muted">{t("agentRoles.editor.toolPackReason")}</p>
          </div>
          <div className="agent-role-toolpack-value">
            <code>{effective.toolPack}</code>
            <RoleFieldMeta source={sources.toolPack} />
            <span className="muted">
              {t("agentRoles.editor.allowedPacks", {
                packs: role.definition.allowedToolPacks.join(", "),
              })}
            </span>
          </div>
        </div>

        <CapabilityProbePanel
          role={role}
          provider={draftProvider}
          model={draftModel}
          capability={draftCapability}
          busy={draftProbe.running}
          disabled={disabled || busy || probe.running}
          result={draftProbe.result}
          error={draftProbe.error}
          onProbe={() => onProbe(draftProvider, draftModel)}
        />

        {draftCapability && (
          <p className="muted">
            {t("agentRoles.editor.probeHint", {
              state: draftCapability.verificationState,
            })}
          </p>
        )}

        {confirmDisable && (
          <div className="ui-callout ui-callout--danger" role="alert">
            <p>{t("agentRoles.editor.confirmDisable")}</p>
            <div className="row">
              <Button
                type="button"
                variant="danger"
                disabled={busy || disabled}
                onClick={confirmDisableAndSave}
              >
                {t("agentRoles.editor.confirmDisableAction")}
              </Button>
              <Button
                type="button"
                disabled={busy || disabled}
                onClick={() => setConfirmDisable(false)}
              >
                {t("common.cancel")}
              </Button>
            </div>
          </div>
        )}

        <div className="row">
          <Button
            type="submit"
            variant="primary"
            busy={busy}
            disabled={busy || disabled}
          >
            {busy ? t("agentRoles.editor.saving") : t("agentRoles.editor.save")}
          </Button>
          <Button
            type="button"
            variant="danger"
            disabled={busy || disabled || role.isDefault}
            onClick={() => setConfirmReset(true)}
          >
            {t("agentRoles.editor.reset")}
          </Button>
          <span className="muted">
            {role.isDefault
              ? t("agentRoles.editor.resetUnavailable")
              : t("agentRoles.editor.resetHelp")}
          </span>
        </div>
      </form>

      {confirmReset && (
        <div className="ui-callout ui-callout--danger" role="alert">
          <p>
            {t("agentRoles.editor.confirmReset", {
              role: role.definition.displayName,
              revision: role.defaultRevision,
            })}
          </p>
          <div className="row">
            <Button
              type="button"
              variant="danger"
              disabled={busy || disabled}
              onClick={() => {
                setConfirmReset(false);
                onReset();
              }}
            >
              {t("agentRoles.editor.confirmResetAction")}
            </Button>
            <Button
              type="button"
              disabled={busy || disabled}
              onClick={() => setConfirmReset(false)}
            >
              {t("common.cancel")}
            </Button>
          </div>
        </div>
      )}

      <details className="agent-role-defaults">
        <summary>{t("agentRoles.editor.defaultValues")}</summary>
        <p className="muted">{t("agentRoles.editor.defaultHint")}</p>
        <dl className="agent-role-facts">
          <div>
            <dt>{t("agentRoles.route.enabled")}</dt>
            <dd>
              {role.defaultRoute.enabled ? t("common.yes") : t("common.no")}
            </dd>
          </div>
          <div>
            <dt>{t("agentRoles.route.provider")}</dt>
            <dd>{role.defaultRoute.provider || "—"}</dd>
          </div>
          <div>
            <dt>{t("agentRoles.route.model")}</dt>
            <dd>{role.defaultRoute.model || "—"}</dd>
          </div>
          <div>
            <dt>{t("agentRoles.route.baseUrl")}</dt>
            <dd>{role.defaultRoute.baseUrl || "—"}</dd>
          </div>
          <div>
            <dt>{t("agentRoles.route.thinking")}</dt>
            <dd>{role.defaultRoute.thinking}</dd>
          </div>
          <div>
            <dt>{t("agentRoles.route.maxInputTokens")}</dt>
            <dd>{formatNumber(role.defaultRoute.maxInputTokens)}</dd>
          </div>
          <div>
            <dt>{t("agentRoles.route.maxOutputTokens")}</dt>
            <dd>{formatNumber(role.defaultRoute.maxOutputTokens)}</dd>
          </div>
          <div>
            <dt>{t("agentRoles.route.timeoutSeconds")}</dt>
            <dd>{role.defaultRoute.timeoutSeconds}</dd>
          </div>
          <div>
            <dt>{t("agentRoles.route.maxRetries")}</dt>
            <dd>{role.defaultRoute.maxRetries}</dd>
          </div>
          <div>
            <dt>{t("agentRoles.route.maxConcurrency")}</dt>
            <dd>{role.defaultRoute.maxConcurrency}</dd>
          </div>
          <div>
            <dt>{t("agentRoles.fallback.policy")}</dt>
            <dd>
              {role.defaultRoute.fallbackPolicy === "DECLARED_ROUTE"
                ? t("agentRoles.fallback.declared")
                : t("agentRoles.fallback.failClosed")}
            </dd>
          </div>
          <div>
            <dt>{t("agentRoles.editor.fallbackLegend")}</dt>
            <dd>
              {role.defaultRoute.fallback === null
                ? "—"
                : `${role.defaultRoute.fallback.provider}/${role.defaultRoute.fallback.model}/${role.defaultRoute.fallback.thinking}`}
            </dd>
          </div>
          <div>
            <dt>{t("agentRoles.editor.toolPack")}</dt>
            <dd>{role.defaultRoute.toolPack}</dd>
          </div>
        </dl>
      </details>

      <AuditList
        title={t("agentRoles.audit.roleTitle", {
          role: role.definition.displayName,
        })}
        entries={audit.entries}
        error={audit.error}
        loading={audit.loading}
        onRetry={onRetryAudit}
      />
    </Panel>
  );
}
