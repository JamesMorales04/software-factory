import { type FormEvent, useEffect, useRef, useState } from "react";
import type {
  AgentToolCatalogEntry,
  AgentToolCatalogSource,
  AgentToolCatalogSourceKind,
  AgentToolSourceRegisterRequest,
} from "../../coreApi";
import { formatTimestamp } from "../../format";
import { useI18n } from "../../i18n";
import { Badge } from "../ui/Badge";
import { Button } from "../ui/Button";
import { Input, Select } from "../ui/Field";
import { Panel } from "../ui/Surface";
import { ToolScopeSummary } from "./ToolScope";

interface RegisterDraft {
  sourceId: string;
  sourceKind: AgentToolCatalogSourceKind;
  displayName: string;
  sourceUri: string;
  reason: string;
}

type RegisterErrors = Partial<Record<keyof RegisterDraft, string>>;

type PolicyAction = "TRUST" | "ADD_TO_POLICY" | "REMOVE_FROM_POLICY";

interface PolicyTarget {
  source: AgentToolCatalogSource;
  action: PolicyAction;
}

const EMPTY_REGISTER: RegisterDraft = {
  sourceId: "",
  sourceKind: "MCP_SERVER",
  displayName: "",
  sourceUri: "",
  reason: "",
};

function sourceIdIsValid(value: string): boolean {
  return /^[a-z0-9][a-z0-9._-]{0,63}$/.test(value);
}

export function ToolCatalogPanel({
  sources,
  entries,
  sourcesLoading,
  sourcesError,
  entriesError,
  policyTrustedSources,
  policyEditsPending,
  policyProjectionInvalid,
  busy,
  actionError,
  notice,
  onRegister,
  onTrust,
  onSetPolicyTrust,
  onRefresh,
}: {
  sources: AgentToolCatalogSource[];
  entries: AgentToolCatalogEntry[];
  sourcesLoading: boolean;
  sourcesError: string | null;
  entriesError: string | null;
  policyTrustedSources: string[];
  policyEditsPending: boolean;
  policyProjectionInvalid: boolean;
  busy: boolean;
  actionError: string | null;
  notice: string | null;
  onRegister: (input: AgentToolSourceRegisterRequest) => Promise<boolean>;
  onTrust: (sourceId: string, reason: string) => Promise<boolean>;
  onSetPolicyTrust: (
    sourceId: string,
    trusted: boolean,
    reason: string,
  ) => Promise<boolean>;
  onRefresh: () => void;
}) {
  const { t, locale } = useI18n();
  const [draft, setDraft] = useState<RegisterDraft>(EMPTY_REGISTER);
  const [errors, setErrors] = useState<RegisterErrors>({});
  const [target, setTarget] = useState<PolicyTarget | null>(null);
  const [reason, setReason] = useState("");
  const [reasonError, setReasonError] = useState<string | null>(null);
  const confirmRef = useRef<HTMLButtonElement>(null);
  const formRef = useRef<HTMLFormElement>(null);

  useEffect(() => {
    if (target) confirmRef.current?.focus();
  }, [target]);

  function update(patch: Partial<RegisterDraft>) {
    setDraft((current) => ({ ...current, ...patch }));
    setErrors({});
  }

  async function register(event: FormEvent) {
    event.preventDefault();
    const next: RegisterErrors = {};
    if (!sourceIdIsValid(draft.sourceId.trim())) {
      next.sourceId = t("toolGrants.catalog.validation.sourceId");
    }
    if (draft.displayName.trim() === "") {
      next.displayName = t("toolGrants.catalog.validation.displayName");
    } else if (draft.displayName.trim().length > 128) {
      next.displayName = t("toolGrants.catalog.validation.displayNameLength");
    }
    if (draft.sourceUri.trim() !== "") {
      try {
        const url = new URL(draft.sourceUri.trim());
        if (url.protocol !== "https:" || url.host === "") {
          next.sourceUri = t("toolGrants.catalog.validation.https");
        }
      } catch {
        next.sourceUri = t("toolGrants.catalog.validation.https");
      }
    }
    if (draft.reason.trim() === "") {
      next.reason = t("toolGrants.catalog.validation.reason");
    }
    if (Object.keys(next).length > 0) {
      setErrors(next);
      window.requestAnimationFrame(() =>
        formRef.current
          ?.querySelector<HTMLElement>('[aria-invalid="true"]')
          ?.focus(),
      );
      return;
    }
    const accepted = await onRegister({
      sourceId: draft.sourceId.trim(),
      sourceKind: draft.sourceKind,
      displayName: draft.displayName.trim(),
      sourceUri: draft.sourceUri.trim(),
      reason: draft.reason.trim(),
    });
    if (accepted) {
      setDraft(EMPTY_REGISTER);
      setErrors({});
    }
  }

  function requestAction(source: AgentToolCatalogSource, action: PolicyAction) {
    setTarget({ source, action });
    setReason("");
    setReasonError(null);
  }

  function actionLabel(action: PolicyAction): string {
    if (action === "TRUST") return t("toolGrants.catalog.trustAction");
    if (action === "ADD_TO_POLICY")
      return t("toolGrants.catalog.addToPolicyAction");
    return t("toolGrants.catalog.removeFromPolicyAction");
  }

  function actionTitle(target: PolicyTarget): string {
    if (target.action === "TRUST") {
      return t("toolGrants.catalog.confirmTrustTitle", {
        source: target.source.displayName,
      });
    }
    if (target.action === "ADD_TO_POLICY") {
      return t("toolGrants.catalog.confirmAddTitle", {
        source: target.source.displayName,
      });
    }
    return t("toolGrants.catalog.confirmRemoveTitle", {
      source: target.source.displayName,
    });
  }

  function actionEffect(target: PolicyTarget): string {
    if (target.action === "TRUST") {
      return t("toolGrants.catalog.confirmTrustEffect");
    }
    if (target.action === "ADD_TO_POLICY") {
      return t("toolGrants.catalog.confirmAddEffect");
    }
    return t("toolGrants.catalog.confirmRemoveEffect");
  }

  async function confirm() {
    if (!target) return;
    if (reason.trim() === "") {
      setReasonError(t("toolGrants.catalog.reasonRequired"));
      return;
    }
    const sourceId = target.source.sourceId;
    let accepted = false;
    if (target.action === "TRUST") {
      accepted = await onTrust(sourceId, reason.trim());
    } else {
      accepted = await onSetPolicyTrust(
        sourceId,
        target.action === "ADD_TO_POLICY",
        reason.trim(),
      );
    }
    if (accepted) {
      setTarget(null);
      setReason("");
    }
  }

  return (
    <Panel data-testid="tool-catalog-panel">
      <div className="tool-grants-section-head">
        <div>
          <h2>{t("toolGrants.catalog.title")}</h2>
          <p className="muted">{t("toolGrants.catalog.description")}</p>
        </div>
        <Button size="sm" busy={sourcesLoading} onClick={onRefresh}>
          {t("toolGrants.catalog.refresh")}
        </Button>
      </div>

      <p className="ui-callout ui-callout--info">
        {t("toolGrants.catalog.trustOneWay")}
      </p>

      {sourcesError && (
        <div className="ui-callout ui-callout--danger" role="alert">
          <p>{sourcesError}</p>
          <Button size="sm" onClick={onRefresh}>
            {t("common.retry")}
          </Button>
        </div>
      )}
      {actionError && (
        <div className="ui-callout ui-callout--danger" role="alert">
          <p>{actionError}</p>
        </div>
      )}
      {notice && (
        <p className="notice" role="status">
          {notice}
        </p>
      )}
      {policyEditsPending && (
        <p className="ui-callout ui-callout--attention" role="status">
          {t("toolGrants.catalog.savePolicyFirst")}
        </p>
      )}
      {policyProjectionInvalid && (
        <p className="ui-callout ui-callout--danger" role="alert">
          {t("toolGrants.catalog.invalidPolicy")}
        </p>
      )}

      {sourcesLoading && sources.length === 0 && (
        <p className="muted" role="status">
          {t("toolGrants.catalog.loading")}
        </p>
      )}
      {!sourcesLoading && !sourcesError && sources.length === 0 && (
        <p className="muted">{t("toolGrants.catalog.empty")}</p>
      )}

      {sources.length > 0 && (
        <div className="table-responsive tool-grants-table">
          <table>
            <caption className="ui-visually-hidden">
              {t("toolGrants.catalog.title")}
            </caption>
            <thead>
              <tr>
                <th scope="col">{t("toolGrants.catalog.source")}</th>
                <th scope="col">{t("toolGrants.catalog.kind")}</th>
                <th scope="col">{t("toolGrants.catalog.uri")}</th>
                <th scope="col">{t("toolGrants.catalog.catalogTrust")}</th>
                <th scope="col">{t("toolGrants.catalog.policyTrust")}</th>
                <th scope="col">{t("toolGrants.catalog.registered")}</th>
                <th scope="col">{t("toolGrants.catalog.actions")}</th>
              </tr>
            </thead>
            <tbody>
              {sources.map((source) => {
                const policyTrusted = policyTrustedSources.includes(
                  source.sourceId,
                );
                return (
                  <tr key={source.sourceId}>
                    <th scope="row" data-label={t("toolGrants.catalog.source")}>
                      <strong>{source.displayName}</strong>
                      <br />
                      <code>{source.sourceId}</code>
                    </th>
                    <td data-label={t("toolGrants.catalog.kind")}>
                      {source.sourceKind}
                    </td>
                    <td data-label={t("toolGrants.catalog.uri")}>
                      {source.sourceUri || t("toolGrants.value.none")}
                    </td>
                    <td data-label={t("toolGrants.catalog.catalogTrust")}>
                      {source.trusted ? (
                        <Badge tone="success">
                          {t("toolGrants.catalog.trusted")}
                        </Badge>
                      ) : (
                        <Badge tone="attention">
                          {t("toolGrants.catalog.untrusted")}
                        </Badge>
                      )}
                    </td>
                    <td data-label={t("toolGrants.catalog.policyTrust")}>
                      {policyTrusted ? (
                        <Badge tone="info">
                          {t("toolGrants.catalog.inPolicy")}
                        </Badge>
                      ) : (
                        <Badge tone="neutral">
                          {t("toolGrants.catalog.notInPolicy")}
                        </Badge>
                      )}
                    </td>
                    <td data-label={t("toolGrants.catalog.registered")}>
                      {source.registeredBy}
                      <br />
                      <span className="muted">
                        {formatTimestamp(source.registeredAt, locale)}
                      </span>
                    </td>
                    <td data-label={t("toolGrants.catalog.actions")}>
                      <div className="tool-grants-row-actions">
                        {!source.trusted && (
                          <Button
                            size="sm"
                            disabled={busy}
                            onClick={() => requestAction(source, "TRUST")}
                          >
                            {t("toolGrants.catalog.trustAction")}
                          </Button>
                        )}
                        {source.trusted && !policyTrusted && (
                          <Button
                            size="sm"
                            disabled={
                              busy ||
                              policyEditsPending ||
                              policyProjectionInvalid
                            }
                            onClick={() =>
                              requestAction(source, "ADD_TO_POLICY")
                            }
                          >
                            {t("toolGrants.catalog.addToPolicyAction")}
                          </Button>
                        )}
                        {source.trusted && policyTrusted && (
                          <Button
                            size="sm"
                            variant="danger"
                            disabled={
                              busy ||
                              policyEditsPending ||
                              policyProjectionInvalid
                            }
                            onClick={() =>
                              requestAction(source, "REMOVE_FROM_POLICY")
                            }
                          >
                            {t("toolGrants.catalog.removeFromPolicyAction")}
                          </Button>
                        )}
                      </div>
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}

      {target && (
        <div className="ui-callout ui-callout--attention" role="alert">
          <h3>{actionTitle(target)}</h3>
          <p>{actionEffect(target)}</p>
          <Input
            label={t("toolGrants.catalog.reason")}
            value={reason}
            onChange={(event) => {
              setReason(event.target.value);
              setReasonError(null);
            }}
            error={reasonError}
            help={t("toolGrants.catalog.reasonHelp")}
            maxLength={2_048}
            autoComplete="off"
          />
          <div className="row">
            <Button
              ref={confirmRef}
              variant={
                target.action === "REMOVE_FROM_POLICY" ? "danger" : "primary"
              }
              busy={busy}
              disabled={busy || reason.trim() === ""}
              onClick={() => void confirm()}
            >
              {actionLabel(target.action)}
            </Button>
            <Button disabled={busy} onClick={() => setTarget(null)}>
              {t("common.cancel")}
            </Button>
          </div>
        </div>
      )}

      <details className="agent-role-defaults">
        <summary>
          {t("toolGrants.catalog.entriesTitle", { count: entries.length })}
        </summary>
        <p className="muted">{t("toolGrants.catalog.entriesDescription")}</p>
        {entriesError && (
          <div className="ui-callout ui-callout--danger" role="alert">
            <p>{entriesError}</p>
          </div>
        )}
        {!entriesError && entries.length === 0 && (
          <p className="muted">{t("toolGrants.catalog.entriesEmpty")}</p>
        )}
        {entries.length > 0 && (
          <div className="table-responsive tool-grants-table">
            <table>
              <caption className="ui-visually-hidden">
                {t("toolGrants.catalog.entriesTitle", {
                  count: entries.length,
                })}
              </caption>
              <thead>
                <tr>
                  <th scope="col">{t("toolGrants.catalog.tool")}</th>
                  <th scope="col">{t("toolGrants.catalog.source")}</th>
                  <th scope="col">{t("toolGrants.catalog.class")}</th>
                  <th scope="col">{t("toolGrants.catalog.flags")}</th>
                  <th scope="col">{t("toolGrants.catalog.roles")}</th>
                  <th scope="col">{t("toolGrants.catalog.enabled")}</th>
                  <th scope="col">{t("toolGrants.catalog.schema")}</th>
                </tr>
              </thead>
              <tbody>
                {entries.map((entry) => (
                  <tr key={entry.toolId}>
                    <th scope="row" data-label={t("toolGrants.catalog.tool")}>
                      <code>{entry.toolId}</code>
                    </th>
                    <td data-label={t("toolGrants.catalog.source")}>
                      <code>{entry.sourceId}</code>
                    </td>
                    <td data-label={t("toolGrants.catalog.class")}>
                      {entry.capabilityClass}
                    </td>
                    <td data-label={t("toolGrants.catalog.flags")}>
                      {entry.readOnly
                        ? t("toolGrants.catalog.readOnly")
                        : t("toolGrants.catalog.mutating")}
                      {entry.sideEffects
                        ? ` · ${t("toolGrants.catalog.sideEffects")}`
                        : ""}
                    </td>
                    <td data-label={t("toolGrants.catalog.roles")}>
                      {entry.roles.join(", ")}
                    </td>
                    <td data-label={t("toolGrants.catalog.enabled")}>
                      {entry.enabled
                        ? t("toolGrants.value.yes")
                        : t("toolGrants.value.no")}
                    </td>
                    <td data-label={t("toolGrants.catalog.schema")}>
                      <ToolScopeSummary scope={entry.defaultScope} compact />
                      <br />
                      <code title={entry.schemaSha256}>
                        {entry.schemaSha256.slice(0, 12)}…
                      </code>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </details>

      <details className="agent-role-defaults">
        <summary>{t("toolGrants.catalog.registerTitle")}</summary>
        <form
          ref={formRef}
          className="settings-form"
          onSubmit={(event) => void register(event)}
          noValidate
        >
          <p className="muted">{t("toolGrants.catalog.registerHelp")}</p>
          <div className="agent-role-grid">
            <Input
              label={t("toolGrants.catalog.sourceId")}
              value={draft.sourceId}
              onChange={(event) => update({ sourceId: event.target.value })}
              help={t("toolGrants.catalog.sourceIdHelp")}
              error={errors.sourceId}
              maxLength={64}
              autoComplete="off"
            />
            <Select
              label={t("toolGrants.catalog.kind")}
              value={draft.sourceKind}
              onChange={(event) =>
                update({
                  sourceKind: event.target.value as AgentToolCatalogSourceKind,
                })
              }
            >
              <option value="MCP_SERVER">MCP_SERVER</option>
              <option value="ADAPTER">ADAPTER</option>
              <option value="CORE">CORE</option>
            </Select>
            <Input
              label={t("toolGrants.catalog.displayName")}
              value={draft.displayName}
              onChange={(event) => update({ displayName: event.target.value })}
              error={errors.displayName}
              maxLength={128}
              autoComplete="off"
            />
            <Input
              label={t("toolGrants.catalog.sourceUri")}
              value={draft.sourceUri}
              onChange={(event) => update({ sourceUri: event.target.value })}
              help={t("toolGrants.catalog.sourceUriHelp")}
              error={errors.sourceUri}
              inputMode="url"
              autoComplete="off"
            />
          </div>
          <Input
            label={t("toolGrants.catalog.reason")}
            value={draft.reason}
            onChange={(event) => update({ reason: event.target.value })}
            help={t("toolGrants.catalog.reasonHelp")}
            error={errors.reason}
            maxLength={2_048}
            autoComplete="off"
          />
          <div className="row">
            <Button type="submit" variant="primary" busy={busy} disabled={busy}>
              {t("toolGrants.catalog.registerAction")}
            </Button>
            <span className="muted">
              {t("toolGrants.catalog.registerConsequence")}
            </span>
          </div>
        </form>
      </details>
    </Panel>
  );
}
