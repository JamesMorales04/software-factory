import { useEffect, useState } from "react";
import type {
  AgentModelCapabilities,
  AgentRoleConfigView,
  AgentRoleRoute,
  AgentThinking,
  ReviewerRouteOverride,
  ReviewerRouteOverrideInput,
  ReviewerSpecialization,
} from "../../coreApi";
import { CoreApiError } from "../../coreApi";
import { formatTimestamp } from "../../format";
import { type MessageKey, useI18n } from "../../i18n";
import { Badge } from "../ui/Badge";
import { Button } from "../ui/Button";
import { Select } from "../ui/Field";
import { Panel } from "../ui/Surface";
import { THINKING_OPTIONS } from "./agentRoleDraft";

export const REVIEWER_SPECIALIZATIONS: ReviewerSpecialization[] = [
  "functional",
  "architecture",
  "code_quality",
  "security",
  "testing",
  "operability",
];

const LABEL_KEYS: Record<ReviewerSpecialization, MessageKey> = {
  functional: "agentRoles.reviewer.specialization.functional",
  architecture: "agentRoles.reviewer.specialization.architecture",
  code_quality: "agentRoles.reviewer.specialization.code_quality",
  security: "agentRoles.reviewer.specialization.security",
  testing: "agentRoles.reviewer.specialization.testing",
  operability: "agentRoles.reviewer.specialization.operability",
};

function unique(values: string[]): string[] {
  return [...new Set(values.filter((value) => value !== ""))];
}

function overrideError(
  cause: unknown,
  t: ReturnType<typeof useI18n>["t"],
): string {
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

function ReviewerOverrideRow({
  specialization,
  baseRoute,
  override,
  capabilities,
  disabled,
  onSaveOverride,
  onClearOverride,
}: {
  specialization: ReviewerSpecialization;
  baseRoute: AgentRoleRoute;
  override: ReviewerRouteOverride | undefined;
  capabilities: AgentModelCapabilities[];
  disabled: boolean;
  onSaveOverride: (
    specialization: ReviewerSpecialization,
    input: ReviewerRouteOverrideInput,
  ) => Promise<ReviewerRouteOverride>;
  onClearOverride: (
    specialization: ReviewerSpecialization,
    expectedRevision: number,
  ) => Promise<void>;
}) {
  const { t, locale } = useI18n();
  const inheritedProvider = baseRoute.provider;
  const inheritedModel = baseRoute.model;
  const inheritedThinking = baseRoute.thinking;
  const [provider, setProvider] = useState(
    override?.provider ?? inheritedProvider,
  );
  const [model, setModel] = useState(override?.model ?? inheritedModel);
  const [thinking, setThinking] = useState<AgentThinking>(
    override?.thinking ?? inheritedThinking,
  );
  const [saving, setSaving] = useState(false);
  const [clearing, setClearing] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  useEffect(() => {
    setProvider(override?.provider ?? inheritedProvider);
    setModel(override?.model ?? inheritedModel);
    setThinking(override?.thinking ?? inheritedThinking);
  }, [override, inheritedProvider, inheritedModel, inheritedThinking]);

  const providers = unique([
    ...capabilities.map((entry) => entry.provider),
    inheritedProvider,
    override?.provider ?? "",
  ]).sort();

  function modelsFor(providerName: string): string[] {
    return unique([
      ...capabilities
        .filter((entry) => entry.provider === providerName)
        .map((entry) => entry.model),
      ...(providerName === inheritedProvider ? [inheritedModel] : []),
      ...(override && providerName === override.provider
        ? [override.model]
        : []),
    ]).sort();
  }

  const busy = saving || clearing;
  const locked = disabled || busy;
  const effectiveProvider = override?.provider ?? inheritedProvider;
  const effectiveModel = override?.model ?? inheritedModel;
  const effectiveThinking = override?.thinking ?? inheritedThinking;
  const summary = override
    ? t("agentRoles.reviewer.overrideSummary", {
        provider: effectiveProvider || "—",
        model: effectiveModel || "—",
        thinking: t(`agentRoles.thinking.${effectiveThinking}`),
      })
    : t("agentRoles.reviewer.inheritedSummary", {
        provider: effectiveProvider || "—",
        model: effectiveModel || "—",
        thinking: t(`agentRoles.thinking.${effectiveThinking}`),
      });
  const routeReady = provider !== "" && model !== "";

  function changeProvider(nextProvider: string) {
    const models = modelsFor(nextProvider);
    setProvider(nextProvider);
    setModel(models[0] ?? "");
    setError(null);
    setNotice(null);
  }

  async function save() {
    if (!routeReady) {
      setError(t("agentRoles.reviewer.routeRequired"));
      return;
    }
    setSaving(true);
    setError(null);
    setNotice(null);
    try {
      const saved = await onSaveOverride(specialization, {
        expectedRevision: override?.revision ?? null,
        provider,
        model,
        thinking,
      });
      setNotice(t("agentRoles.reviewer.saved", { revision: saved.revision }));
    } catch (cause) {
      setError(overrideError(cause, t));
    } finally {
      setSaving(false);
    }
  }

  async function clear() {
    if (!override) return;
    setClearing(true);
    setError(null);
    setNotice(null);
    try {
      await onClearOverride(specialization, override.revision);
      setNotice(t("agentRoles.reviewer.cleared"));
    } catch (cause) {
      setError(overrideError(cause, t));
    } finally {
      setClearing(false);
    }
  }

  return (
    <section
      className="agent-reviewer-override"
      aria-label={t(LABEL_KEYS[specialization])}
      data-testid={`reviewer-override-${specialization}`}
    >
      <div className="agent-reviewer-override-head">
        <div>
          <h4>
            {t(LABEL_KEYS[specialization])} <code>{specialization}</code>
          </h4>
          <span className="agent-role-note">{summary}</span>
        </div>
        <div className="agent-role-badges">
          <Badge tone={override ? "accent" : "neutral"}>
            {override
              ? t("agentRoles.reviewer.override")
              : t("agentRoles.reviewer.inherited")}
          </Badge>
          {override && (
            <>
              <Badge tone="info">{override.source}</Badge>
              <span className="agent-role-note">
                {t("agentRoles.editor.revision", {
                  revision: override.revision,
                })}{" "}
                · {formatTimestamp(override.updatedAt, locale)}
              </span>
            </>
          )}
        </div>
      </div>

      <div className="agent-reviewer-override-fields">
        <Select
          label={t("agentRoles.reviewer.provider")}
          value={provider}
          disabled={locked}
          onChange={(event) => changeProvider(event.target.value)}
        >
          <option value="">{t("agentRoles.route.selectProvider")}</option>
          {providers.map((entry) => (
            <option key={entry} value={entry}>
              {entry}
            </option>
          ))}
        </Select>

        <Select
          label={t("agentRoles.reviewer.model")}
          value={model}
          disabled={locked}
          onChange={(event) => {
            setModel(event.target.value);
            setError(null);
            setNotice(null);
          }}
        >
          <option value="">{t("agentRoles.route.selectModel")}</option>
          {modelsFor(provider).map((entry) => (
            <option key={entry} value={entry}>
              {entry}
            </option>
          ))}
        </Select>

        <Select
          label={t("agentRoles.reviewer.thinking")}
          value={thinking}
          disabled={locked}
          onChange={(event) => {
            setThinking(event.target.value as AgentThinking);
            setError(null);
            setNotice(null);
          }}
        >
          {THINKING_OPTIONS.map((option) => (
            <option key={option} value={option}>
              {t(`agentRoles.thinking.${option}`)}
            </option>
          ))}
        </Select>
      </div>

      <div className="agent-reviewer-override-actions">
        <Button
          size="sm"
          variant="primary"
          busy={saving}
          disabled={locked || !routeReady}
          onClick={() => void save()}
        >
          {saving
            ? t("agentRoles.reviewer.saving")
            : t("agentRoles.reviewer.saveOverride")}
        </Button>
        <Button
          size="sm"
          variant="danger"
          busy={clearing}
          disabled={locked || !override}
          onClick={() => void clear()}
        >
          {clearing
            ? t("agentRoles.reviewer.clearing")
            : t("agentRoles.reviewer.clearOverride")}
        </Button>
      </div>

      {error && (
        <div className="ui-callout ui-callout--danger" role="alert">
          <p>{error}</p>
        </div>
      )}
      {notice && (
        <p className="notice" role="status">
          {notice}
        </p>
      )}
    </section>
  );
}

export function ReviewerOverrides({
  role,
  capabilities,
  disabled,
  onSaveOverride,
  onClearOverride,
}: {
  role: AgentRoleConfigView;
  capabilities: AgentModelCapabilities[];
  disabled: boolean;
  onSaveOverride: (
    specialization: ReviewerSpecialization,
    input: ReviewerRouteOverrideInput,
  ) => Promise<ReviewerRouteOverride>;
  onClearOverride: (
    specialization: ReviewerSpecialization,
    expectedRevision: number,
  ) => Promise<void>;
}) {
  const { t } = useI18n();
  const overrides = role.reviewerSpecializationOverrides;
  const baseRoute = role.effectiveRoute;

  return (
    <Panel className="agent-role-editor" data-testid="reviewer-overrides">
      <div className="section-heading">
        <div>
          <h3>{t("agentRoles.reviewer.title")}</h3>
          <p className="muted">{t("agentRoles.reviewer.description")}</p>
        </div>
        <Badge tone="info">
          {t("agentRoles.reviewer.baseRoute")}:{" "}
          {t("agentRoles.reviewer.baseSummary", {
            provider: baseRoute.provider || "—",
            model: baseRoute.model || "—",
            thinking: t(`agentRoles.thinking.${baseRoute.thinking}`),
          })}
        </Badge>
      </div>
      {overrides === undefined || overrides === null ? (
        <p className="muted" role="status">
          {t("agentRoles.reviewer.notExposed")}
        </p>
      ) : (
        <div className="agent-reviewer-overrides">
          {REVIEWER_SPECIALIZATIONS.map((specialization) => {
            const override = overrides.find(
              (entry) => entry.specialization === specialization,
            );
            return (
              <ReviewerOverrideRow
                key={specialization}
                specialization={specialization}
                baseRoute={baseRoute}
                override={override}
                capabilities={capabilities}
                disabled={disabled}
                onSaveOverride={onSaveOverride}
                onClearOverride={onClearOverride}
              />
            );
          })}
        </div>
      )}
    </Panel>
  );
}
