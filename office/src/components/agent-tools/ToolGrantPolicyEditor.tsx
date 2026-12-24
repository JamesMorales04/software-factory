import {
  type FormEvent,
  type ReactNode,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import type {
  AgentToolAcquisitionPolicy,
  AgentToolCatalogSource,
  AgentToolGrantPolicyView,
  AgentToolPolicyAuditEntry,
  ToolCapabilityClass,
} from "../../coreApi";
import { formatTimestamp } from "../../format";
import { useI18n } from "../../i18n";
import { Badge } from "../ui/Badge";
import { Button } from "../ui/Button";
import { Checkbox, Input, Select } from "../ui/Field";
import { Panel } from "../ui/Surface";
import {
  isOwnerOnlyClass,
  policyIsSeededDefault,
  TOOL_CAPABILITY_CLASSES,
  TOOL_GRANT_LIMITS,
  TOOL_MISSING_ACTIONS,
  type ToolClassDisposition,
  type ToolGrantPolicyDraft,
  type ToolGrantPolicyErrors,
  toolGrantPolicyDraftFromPolicy,
  toolGrantPolicyFromDraft,
  validateToolGrantDraft,
} from "./toolGrantDraft";

export interface ToolPolicyAuditState {
  entries: AgentToolPolicyAuditEntry[] | null;
  error: string | null;
  loading: boolean;
}

function SourceBadge({ source }: { source: string | undefined }) {
  const { t } = useI18n();
  const value = source ?? "SEEDED_DEFAULT";
  return (
    <Badge tone={value === "OWNER" ? "accent" : "neutral"}>
      {t(
        value === "OWNER"
          ? "toolGrants.source.owner"
          : "toolGrants.source.seededDefault",
      )}
    </Badge>
  );
}

function FieldLabel({ children }: { children: ReactNode }) {
  return <span className="tool-grants-field-label">{children}</span>;
}

function missingActionLabel(
  action: (typeof TOOL_MISSING_ACTIONS)[number],
  t: ReturnType<typeof useI18n>["t"],
): string {
  if (action === "AUTO_GRANT_THEN_REPLAN") {
    return t("toolGrants.missing.AUTO_GRANT_THEN_REPLAN");
  }
  if (action === "REPLAN_THEN_ESCALATE") {
    return t("toolGrants.missing.REPLAN_THEN_ESCALATE");
  }
  return t("toolGrants.missing.BLOCK");
}

function classLabel(
  classId: ToolCapabilityClass,
  t: ReturnType<typeof useI18n>["t"],
): string {
  const keys: Record<ToolCapabilityClass, Parameters<typeof t>[0]> = {
    READ_REPOSITORY: "toolGrants.class.READ_REPOSITORY",
    WRITE_SCOPED: "toolGrants.class.WRITE_SCOPED",
    EXECUTE_FROZEN: "toolGrants.class.EXECUTE_FROZEN",
    EXECUTE_ARBITRARY: "toolGrants.class.EXECUTE_ARBITRARY",
    MCP_READONLY: "toolGrants.class.MCP_READONLY",
    NETWORK: "toolGrants.class.NETWORK",
    SECRETS: "toolGrants.class.SECRETS",
    NEW_MCP_SERVER: "toolGrants.class.NEW_MCP_SERVER",
    EXTERNAL_SIDE_EFFECT: "toolGrants.class.EXTERNAL_SIDE_EFFECT",
  };
  return t(keys[classId]);
}

export function ToolGrantPolicyEditor({
  view,
  sources,
  sourcesError,
  busy,
  saveError,
  notice,
  staleRevision,
  audit,
  onSave,
  onReset,
  onReload,
  onRetryAudit,
  onRetrySources,
  onDirtyChange,
}: {
  view: AgentToolGrantPolicyView;
  sources: AgentToolCatalogSource[];
  sourcesError: string | null;
  busy: boolean;
  saveError: string | null;
  notice: string | null;
  staleRevision: boolean;
  audit: ToolPolicyAuditState;
  onSave: (
    policy: AgentToolAcquisitionPolicy,
    reason: string,
  ) => Promise<boolean>;
  onReset: (reason: string) => Promise<boolean>;
  onReload: () => void;
  onRetryAudit: () => void;
  onRetrySources: () => void;
  onDirtyChange: (dirty: boolean) => void;
}) {
  const { t, locale } = useI18n();
  const initialDraft = useMemo(
    () => toolGrantPolicyDraftFromPolicy(view.policy),
    [view.policy],
  );
  const [draft, setDraft] = useState<ToolGrantPolicyDraft>(initialDraft);
  const [errors, setErrors] = useState<ToolGrantPolicyErrors>({});
  const [reason, setReason] = useState("");
  const [reasonError, setReasonError] = useState<string | null>(null);
  const [confirmDisable, setConfirmDisable] = useState(false);
  const [confirmReset, setConfirmReset] = useState(false);
  const formRef = useRef<HTMLFormElement>(null);
  const disableConfirmRef = useRef<HTMLButtonElement>(null);
  const resetConfirmRef = useRef<HTMLButtonElement>(null);
  const dirty = JSON.stringify(draft) !== JSON.stringify(initialDraft);
  const seededDefault = policyIsSeededDefault(view.sourceManifest);
  const manifest = view.sourceManifest;

  useEffect(() => {
    onDirtyChange(dirty);
    return () => onDirtyChange(false);
  }, [dirty, onDirtyChange]);

  useEffect(() => {
    if (confirmDisable) disableConfirmRef.current?.focus();
  }, [confirmDisable]);

  useEffect(() => {
    if (confirmReset) resetConfirmRef.current?.focus();
  }, [confirmReset]);

  function focusFirstError(next: ToolGrantPolicyErrors) {
    window.requestAnimationFrame(() => {
      if (next.trustedSources) {
        document.getElementById("tool-policy-sources")?.focus();
        return;
      }
      if (next.autoGrantClasses) {
        document.getElementById("tool-policy-classes")?.focus();
        return;
      }
      formRef.current
        ?.querySelector<HTMLElement>('[aria-invalid="true"]')
        ?.focus();
    });
  }

  function update(patch: Partial<ToolGrantPolicyDraft>) {
    setDraft((current) => ({ ...current, ...patch }));
    setErrors({});
    setReasonError(null);
    setConfirmDisable(false);
    setConfirmReset(false);
  }

  function setDisposition(
    classId: ToolCapabilityClass,
    disposition: ToolClassDisposition,
  ) {
    setDraft((current) => ({
      ...current,
      dispositions: { ...current.dispositions, [classId]: disposition },
    }));
    setErrors({});
    setConfirmDisable(false);
    setConfirmReset(false);
  }

  function toggleSource(sourceId: string, checked: boolean) {
    setDraft((current) => {
      const trusted = new Set(current.trustedSources);
      if (checked) trusted.add(sourceId);
      else trusted.delete(sourceId);
      return { ...current, trustedSources: [...trusted] };
    });
    setErrors({});
    setConfirmDisable(false);
    setConfirmReset(false);
  }

  function reasonIsMissing(): boolean {
    if (reason.trim() === "") {
      setReasonError(t("toolGrants.policy.reasonRequired"));
      window.requestAnimationFrame(() =>
        document.getElementById("tool-policy-reason")?.focus(),
      );
      return true;
    }
    setReasonError(null);
    return false;
  }

  async function save() {
    if (reasonIsMissing()) return;
    const accepted = await onSave(
      toolGrantPolicyFromDraft(draft),
      reason.trim(),
    );
    if (accepted) {
      setConfirmDisable(false);
      setConfirmReset(false);
      setReason("");
    }
  }

  function submit(event: FormEvent) {
    event.preventDefault();
    const next = validateToolGrantDraft(draft, t);
    if (Object.keys(next).length > 0) {
      setErrors(next);
      focusFirstError(next);
      return;
    }
    if (initialDraft.enabled && !draft.enabled && !confirmDisable) {
      setConfirmDisable(true);
      return;
    }
    void save();
  }

  function requestReset() {
    if (reasonIsMissing()) return;
    setConfirmReset(true);
  }

  async function reset() {
    if (reasonIsMissing()) return;
    const accepted = await onReset(reason.trim());
    if (accepted) {
      setConfirmReset(false);
      setConfirmDisable(false);
      setReason("");
    }
  }

  const registered = new Map(
    sources.map((source) => [source.sourceId, source] as const),
  );
  const policyOnlySources = draft.trustedSources.filter(
    (sourceId) => !registered.has(sourceId),
  );
  const classSourceValue =
    manifest.autoGrantClasses === "OWNER" ||
    manifest.ownerGrantClasses === "OWNER"
      ? "OWNER"
      : (manifest.autoGrantClasses ?? manifest.ownerGrantClasses);

  return (
    <Panel className="agent-policy-editor" data-testid="tool-grant-policy">
      <div className="agent-role-editor-head">
        <div>
          <h2>{t("toolGrants.policy.title")}</h2>
          <p className="muted">{t("toolGrants.policy.description")}</p>
        </div>
        <div className="agent-role-badges">
          <Badge tone={seededDefault ? "info" : "accent"}>
            {t(
              seededDefault
                ? "toolGrants.policy.seededDefault"
                : "toolGrants.policy.ownerOverride",
            )}
          </Badge>
          <Badge tone="neutral">
            {t("toolGrants.policy.revision", { revision: view.revision })}
          </Badge>
        </div>
      </div>

      <p className="muted">
        {t("toolGrants.policy.meta", {
          scope: t("toolGrants.scope.deployment"),
          revision: view.revision,
          date: formatTimestamp(view.createdAt, locale),
        })}
      </p>
      <p className="muted">
        {t("toolGrants.policy.createdBy", {
          actor: view.createdBy,
          reason: view.reason,
        })}
      </p>
      <p className="muted">
        {t("toolGrants.policy.defaultMeta", {
          revision: view.defaultRevision,
          date: formatTimestamp(view.defaultCreatedAt, locale),
        })}
      </p>

      {staleRevision && (
        <div className="ui-callout ui-callout--attention" role="alert">
          <p>{t("toolGrants.policy.stale")}</p>
          <Button size="sm" onClick={onReload} disabled={busy}>
            {t("toolGrants.policy.reload")}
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
      {!draft.enabled && (
        <div className="ui-callout ui-callout--attention" role="status">
          <p>{t("toolGrants.policy.disabledNote")}</p>
        </div>
      )}

      <form
        ref={formRef}
        className="settings-form"
        onSubmit={submit}
        noValidate
      >
        <Checkbox
          label={
            <>
              <FieldLabel>{t("toolGrants.policy.enabled")}</FieldLabel>
              <span className="muted">
                {t("toolGrants.policy.enabledHelp")}
              </span>
              <SourceBadge source={manifest.enabled} />
            </>
          }
          checked={draft.enabled}
          onChange={(event) => update({ enabled: event.target.checked })}
        />

        <fieldset className="tool-grants-fieldset" id="tool-policy-classes">
          <legend>{t("toolGrants.policy.classesTitle")}</legend>
          <p className="muted">{t("toolGrants.policy.classesHelp")}</p>
          <p className="tool-grants-source-line">
            <span className="muted">{t("toolGrants.policy.classSource")}</span>{" "}
            <SourceBadge source={classSourceValue} />
          </p>
          {errors.autoGrantClasses && (
            <p className="error" role="alert">
              {errors.autoGrantClasses}
            </p>
          )}
          {errors.ownerGrantClasses && (
            <p className="error" role="alert">
              {errors.ownerGrantClasses}
            </p>
          )}
          <div className="tool-grants-class-grid">
            {TOOL_CAPABILITY_CLASSES.map((classId) => {
              const locked = isOwnerOnlyClass(classId);
              const defaultOwner =
                view.defaultPolicy.ownerGrantClasses.includes(classId);
              return (
                <div className="tool-grants-class-row" key={classId}>
                  <div>
                    <code>{classId}</code>{" "}
                    <strong>{classLabel(classId, t)}</strong>
                    <p className="muted">
                      {t(`toolGrants.classHelp.${classId}`)}
                    </p>
                    {locked ? (
                      <Badge tone="attention">
                        {t("toolGrants.policy.ownerOnlyRequired")}
                      </Badge>
                    ) : (
                      defaultOwner && (
                        <Badge tone="attention">
                          {t("toolGrants.policy.ownerOnlyDefault")}
                        </Badge>
                      )
                    )}
                    {locked && (
                      <p className="muted">
                        {t("toolGrants.policy.ownerOnlyLocked", {
                          class: classLabel(classId, t),
                        })}
                      </p>
                    )}
                    {locked && draft.dispositions[classId] !== "OWNER" && (
                      <>
                        <p className="error" role="alert">
                          {t("toolGrants.policy.ownerOnlyInvalid", {
                            class: classLabel(classId, t),
                          })}
                        </p>
                        <Button
                          size="sm"
                          onClick={() => setDisposition(classId, "OWNER")}
                        >
                          {t("toolGrants.policy.restoreOwner")}
                        </Button>
                      </>
                    )}
                  </div>
                  <Select
                    label={t("toolGrants.policy.dispositionFor", {
                      class: classLabel(classId, t),
                    })}
                    value={draft.dispositions[classId]}
                    disabled={locked}
                    onChange={(event) =>
                      setDisposition(
                        classId,
                        event.target.value as ToolClassDisposition,
                      )
                    }
                  >
                    <option value="AUTO">
                      {t("toolGrants.policy.dispositionAuto")}
                    </option>
                    <option value="OWNER">
                      {t("toolGrants.policy.dispositionOwner")}
                    </option>
                  </Select>
                </div>
              );
            })}
          </div>
        </fieldset>

        <fieldset className="tool-grants-fieldset" id="tool-policy-sources">
          <legend>{t("toolGrants.policy.sourcesTitle")}</legend>
          <p className="muted">{t("toolGrants.policy.sourcesHelp")}</p>
          <p className="tool-grants-source-line">
            <span className="muted">
              {t("toolGrants.policy.sourcesSource")}
            </span>{" "}
            <SourceBadge source={manifest.trustedSources} />
          </p>
          {errors.trustedSources && (
            <p className="error" role="alert">
              {errors.trustedSources}
            </p>
          )}
          {sourcesError && (
            <div className="ui-callout ui-callout--danger" role="alert">
              <p>
                {t("toolGrants.policy.sourcesUnavailable", {
                  error: sourcesError,
                })}
              </p>
              <Button size="sm" onClick={onRetrySources}>
                {t("common.retry")}
              </Button>
            </div>
          )}
          <div className="tool-grants-source-grid">
            {sources.map((source) => {
              const checked = draft.trustedSources.includes(source.sourceId);
              return (
                <label className="tool-grants-source-row" key={source.sourceId}>
                  <input
                    type="checkbox"
                    checked={checked}
                    disabled={!source.trusted && !checked}
                    onChange={(event) =>
                      toggleSource(source.sourceId, event.target.checked)
                    }
                  />
                  <span>
                    <strong>{source.displayName}</strong>{" "}
                    <code>{source.sourceId}</code>
                    <span className="muted"> · {source.sourceKind}</span>
                    <br />
                    {source.trusted ? (
                      <Badge tone="success">
                        {t("toolGrants.catalog.trusted")}
                      </Badge>
                    ) : (
                      <Badge tone="attention">
                        {t("toolGrants.catalog.untrusted")}
                      </Badge>
                    )}{" "}
                    {!source.trusted && !checked && (
                      <span className="muted">
                        {t("toolGrants.policy.trustFirst")}
                      </span>
                    )}
                  </span>
                </label>
              );
            })}
            {policyOnlySources.map((sourceId) => (
              <label className="tool-grants-source-row" key={sourceId}>
                <input
                  type="checkbox"
                  checked
                  onChange={(event) =>
                    toggleSource(sourceId, event.target.checked)
                  }
                />
                <span>
                  <code>{sourceId}</code>{" "}
                  <Badge tone="danger">
                    {t("toolGrants.policy.sourceNotInCatalog")}
                  </Badge>
                  <br />
                  <span className="muted">
                    {t("toolGrants.policy.sourceNotInCatalogHelp")}
                  </span>
                </span>
              </label>
            ))}
          </div>
          {draft.trustedSources.length === 0 && (
            <p className="warning" role="status">
              {t("toolGrants.policy.noSourcesWarning")}
            </p>
          )}
          <p className="muted">{t("toolGrants.policy.sourceGateNote")}</p>
        </fieldset>

        <div className="agent-role-grid">
          <Input
            label={
              <>
                {t("toolGrants.policy.maxGrantsPerAttempt")}{" "}
                <SourceBadge source={manifest.maxGrantsPerAttempt} />
              </>
            }
            value={draft.maxGrantsPerAttempt}
            onChange={(event) =>
              update({ maxGrantsPerAttempt: event.target.value })
            }
            placeholder={t("toolGrants.policy.unlimitedPlaceholder")}
            help={t("toolGrants.policy.maxGrantsPerAttemptHelp", {
              max: TOOL_GRANT_LIMITS.maxGrantsPerAttempt,
            })}
            error={errors.maxGrantsPerAttempt}
            inputMode="numeric"
            autoComplete="off"
          />
          <Input
            label={
              <>
                {t("toolGrants.policy.grantTtlSecs")}{" "}
                <SourceBadge source={manifest.grantTtlSecs} />
              </>
            }
            value={draft.grantTtlSecs}
            onChange={(event) => update({ grantTtlSecs: event.target.value })}
            help={t("toolGrants.policy.grantTtlSecsHelp")}
            error={errors.grantTtlSecs}
            inputMode="numeric"
            autoComplete="off"
          />
          <Input
            label={
              <>
                {t("toolGrants.policy.maxTtlSecs")}{" "}
                <SourceBadge source={manifest.maxTtlSecs} />
              </>
            }
            value={draft.maxTtlSecs}
            onChange={(event) => update({ maxTtlSecs: event.target.value })}
            help={t("toolGrants.policy.maxTtlSecsHelp", {
              max: TOOL_GRANT_LIMITS.maxTtlSecs,
            })}
            error={errors.maxTtlSecs}
            inputMode="numeric"
            autoComplete="off"
          />
          <Input
            label={
              <>
                {t("toolGrants.policy.maxReplansBeforeEscalation")}{" "}
                <SourceBadge source={manifest.maxReplansBeforeEscalation} />
              </>
            }
            value={draft.maxReplansBeforeEscalation}
            onChange={(event) =>
              update({ maxReplansBeforeEscalation: event.target.value })
            }
            placeholder={t("toolGrants.policy.unlimitedPlaceholder")}
            help={t("toolGrants.policy.maxReplansBeforeEscalationHelp", {
              max: TOOL_GRANT_LIMITS.maxReplansBeforeEscalation,
            })}
            error={errors.maxReplansBeforeEscalation}
            inputMode="numeric"
            autoComplete="off"
          />
          <Select
            label={
              <>
                {t("toolGrants.policy.onMissingTool")}{" "}
                <SourceBadge source={manifest.onMissingTool} />
              </>
            }
            value={draft.onMissingTool}
            onChange={(event) =>
              update({
                onMissingTool: event.target
                  .value as ToolGrantPolicyDraft["onMissingTool"],
              })
            }
            help={t("toolGrants.policy.onMissingToolHelp")}
          >
            {TOOL_MISSING_ACTIONS.map((action) => (
              <option value={action} key={action}>
                {missingActionLabel(action, t)}
              </option>
            ))}
          </Select>
        </div>

        <Input
          id="tool-policy-reason"
          label={t("toolGrants.policy.changeReason")}
          value={reason}
          onChange={(event) => {
            setReason(event.target.value);
            setReasonError(null);
          }}
          help={t("toolGrants.policy.changeReasonHelp")}
          error={reasonError}
          maxLength={2_048}
          autoComplete="off"
        />

        <div className="row">
          <Button type="submit" variant="primary" busy={busy} disabled={busy}>
            {busy ? t("toolGrants.policy.saving") : t("toolGrants.policy.save")}
          </Button>
          <Button
            type="button"
            variant="danger"
            disabled={busy}
            onClick={requestReset}
          >
            {t("toolGrants.policy.reset")}
          </Button>
          <span className="muted">
            {t("toolGrants.policy.resetHelp", {
              revision: view.defaultRevision,
            })}
          </span>
        </div>
      </form>

      {confirmDisable && (
        <div className="ui-callout ui-callout--danger" role="alert">
          <p>{t("toolGrants.policy.confirmDisable")}</p>
          <div className="row">
            <Button
              ref={disableConfirmRef}
              variant="danger"
              busy={busy}
              disabled={busy}
              onClick={() => void save()}
            >
              {t("toolGrants.policy.confirmDisableAction")}
            </Button>
            <Button disabled={busy} onClick={() => setConfirmDisable(false)}>
              {t("common.cancel")}
            </Button>
          </div>
        </div>
      )}

      {confirmReset && (
        <div className="ui-callout ui-callout--danger" role="alert">
          <p>
            {t("toolGrants.policy.confirmReset", {
              revision: view.defaultRevision,
            })}
          </p>
          <p className="muted">{t("toolGrants.policy.confirmResetReason")}</p>
          <div className="row">
            <Button
              ref={resetConfirmRef}
              variant="danger"
              busy={busy}
              disabled={busy || reason.trim() === ""}
              onClick={() => void reset()}
            >
              {t("toolGrants.policy.confirmResetAction")}
            </Button>
            <Button disabled={busy} onClick={() => setConfirmReset(false)}>
              {t("common.cancel")}
            </Button>
          </div>
        </div>
      )}

      <details className="agent-role-defaults">
        <summary>{t("toolGrants.policy.defaultValues")}</summary>
        <dl className="agent-role-facts">
          <div>
            <dt>{t("toolGrants.policy.enabled")}</dt>
            <dd>
              {view.defaultPolicy.enabled
                ? t("toolGrants.value.yes")
                : t("toolGrants.value.no")}
            </dd>
          </div>
          <div>
            <dt>{t("toolGrants.policy.sourcesTitle")}</dt>
            <dd>{view.defaultPolicy.trustedSources.join(", ")}</dd>
          </div>
          <div>
            <dt>{t("toolGrants.policy.classesTitle")}</dt>
            <dd>
              {t("toolGrants.policy.defaultClasses", {
                auto: view.defaultPolicy.autoGrantClasses.join(", "),
                owner: view.defaultPolicy.ownerGrantClasses.join(", "),
              })}
            </dd>
          </div>
          <div>
            <dt>{t("toolGrants.policy.maxGrantsPerAttempt")}</dt>
            <dd>
              {view.defaultPolicy.maxGrantsPerAttempt === null
                ? t("toolGrants.policy.unlimited")
                : view.defaultPolicy.maxGrantsPerAttempt}
            </dd>
          </div>
          <div>
            <dt>{t("toolGrants.policy.grantTtlSecs")}</dt>
            <dd>{view.defaultPolicy.grantTtlSecs}</dd>
          </div>
          <div>
            <dt>{t("toolGrants.policy.maxTtlSecs")}</dt>
            <dd>{view.defaultPolicy.maxTtlSecs}</dd>
          </div>
          <div>
            <dt>{t("toolGrants.policy.maxReplansBeforeEscalation")}</dt>
            <dd>
              {view.defaultPolicy.maxReplansBeforeEscalation === null
                ? t("toolGrants.policy.unlimited")
                : view.defaultPolicy.maxReplansBeforeEscalation}
            </dd>
          </div>
          <div>
            <dt>{t("toolGrants.policy.onMissingTool")}</dt>
            <dd>{missingActionLabel(view.defaultPolicy.onMissingTool, t)}</dd>
          </div>
        </dl>
        <p className="muted">{t("toolGrants.policy.defaultNote")}</p>
      </details>

      <details className="agent-role-audit" open={false}>
        <summary>
          {audit.entries === null
            ? t("toolGrants.policy.auditTitle")
            : t("toolGrants.policy.auditTitleCount", {
                count: audit.entries.length,
              })}
        </summary>
        {audit.loading && (
          <p className="muted" role="status">
            {t("toolGrants.policy.auditLoading")}
          </p>
        )}
        {audit.error && (
          <div className="ui-callout ui-callout--danger" role="alert">
            <p>{t("toolGrants.policy.auditError", { error: audit.error })}</p>
            <Button size="sm" onClick={onRetryAudit}>
              {t("common.retry")}
            </Button>
          </div>
        )}
        {!audit.loading && !audit.error && audit.entries?.length === 0 && (
          <p className="muted">{t("toolGrants.policy.auditEmpty")}</p>
        )}
        {!audit.loading && !audit.error && (audit.entries?.length ?? 0) > 0 && (
          <div className="table-responsive tool-grants-table">
            <table>
              <caption className="ui-visually-hidden">
                {t("toolGrants.policy.auditTitle")}
              </caption>
              <thead>
                <tr>
                  <th scope="col">{t("toolGrants.policy.auditAction")}</th>
                  <th scope="col">{t("toolGrants.policy.auditRevision")}</th>
                  <th scope="col">{t("toolGrants.policy.auditActor")}</th>
                  <th scope="col">{t("toolGrants.policy.auditReason")}</th>
                  <th scope="col">{t("toolGrants.policy.auditTime")}</th>
                </tr>
              </thead>
              <tbody>
                {audit.entries?.map((entry) => (
                  <tr
                    key={`${entry.revision}:${entry.action}:${entry.createdAt}`}
                  >
                    <td data-label={t("toolGrants.policy.auditAction")}>
                      {entry.action}
                    </td>
                    <td data-label={t("toolGrants.policy.auditRevision")}>
                      {entry.revision}
                    </td>
                    <td data-label={t("toolGrants.policy.auditActor")}>
                      {entry.actor}
                    </td>
                    <td data-label={t("toolGrants.policy.auditReason")}>
                      {entry.reason}
                    </td>
                    <td data-label={t("toolGrants.policy.auditTime")}>
                      {formatTimestamp(entry.createdAt, locale)}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </details>
    </Panel>
  );
}
