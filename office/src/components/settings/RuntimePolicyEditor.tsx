import { useCallback, useEffect, useState } from "react";
import {
  coreApi,
  type ExecutionProgressAction,
  type FactorySettings,
  type UpdateFactorySettings,
} from "../../coreApi";
import { useI18n } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { Badge } from "../ui/Badge";
import { Button } from "../ui/Button";
import { Checkbox, Input, Select } from "../ui/Field";
import { EmptyState, ErrorState, LoadingState, Panel } from "../ui/Surface";

function wholeNumber(value: string): number | null {
  const trimmed = value.trim();
  if (!/^\d+$/.test(trimmed)) return null;
  const parsed = Number(trimmed);
  return Number.isSafeInteger(parsed) ? parsed : null;
}

/**
 * Edits the durable technical runtime policy through Core's validated PUT
 * endpoint. `officePort` and builder image/digest stay deployment-owned and are
 * never editable here.
 */
export function RuntimePolicyEditor() {
  const { t, formatDate } = useI18n();
  const [settings, setSettings] = useState<FactorySettings | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  const [eventPageSize, setEventPageSize] = useState("");
  const [projectTreePageSize, setProjectTreePageSize] = useState("");
  const [projectRefPageSize, setProjectRefPageSize] = useState("");
  const [traceEventLimit, setTraceEventLimit] = useState("");
  const [stageTelemetryLimit, setStageTelemetryLimit] = useState("");
  const [maxPayloadBytes, setMaxPayloadBytes] = useState("");
  const [retentionDays, setRetentionDays] = useState("");
  const [progressEnabled, setProgressEnabled] = useState(true);
  const [identicalFailureThreshold, setIdenticalFailureThreshold] =
    useState("");
  const [noDeltaThreshold, setNoDeltaThreshold] = useState("");
  const [progressAction, setProgressAction] =
    useState<ExecutionProgressAction>("DIAGNOSE");
  const [defaultPlatform, setDefaultPlatform] = useState("");
  const [platforms, setPlatforms] = useState("");
  const [defaultNixpkgs, setDefaultNixpkgs] = useState("");

  const applySettings = useCallback((next: FactorySettings) => {
    setSettings(next);
    setEventPageSize(String(next.storage.eventPageSize));
    setProjectTreePageSize(String(next.storage.projectTreePageSize));
    setProjectRefPageSize(String(next.storage.projectRefPageSize));
    setTraceEventLimit(String(next.storage.traceEventLimit));
    setStageTelemetryLimit(String(next.storage.stageTelemetryLimit));
    setMaxPayloadBytes(String(next.storage.maxPayloadBytes));
    setRetentionDays(
      next.storage.retentionDays === null
        ? ""
        : String(next.storage.retentionDays),
    );
    setProgressEnabled(next.progress.enabled);
    setIdenticalFailureThreshold(
      String(next.progress.identicalFailureThreshold),
    );
    setNoDeltaThreshold(String(next.progress.noDeltaThreshold));
    setProgressAction(next.progress.action);
    setDefaultPlatform(next.environmentBuilder.defaultPlatform);
    setPlatforms(next.environmentBuilder.platforms.join(", "));
    setDefaultNixpkgs(next.environmentBuilder.defaultNixpkgs ?? "");
  }, []);

  const load = useCallback(async () => {
    setLoading(true);
    setLoadError(null);
    try {
      const next = await coreApi.getRuntimeSettings();
      applySettings(next);
    } catch (cause) {
      setLoadError(errorMessage(cause, t("settings.runtimeEditor.loadError")));
    } finally {
      setLoading(false);
    }
  }, [applySettings, t]);

  useEffect(() => {
    void load();
  }, [load]);

  async function save(event: React.FormEvent) {
    event.preventDefault();
    if (!settings) return;
    setError(null);
    setNotice(null);
    const storageNumbers = [
      wholeNumber(eventPageSize),
      wholeNumber(projectTreePageSize),
      wholeNumber(projectRefPageSize),
      wholeNumber(traceEventLimit),
      wholeNumber(stageTelemetryLimit),
      wholeNumber(maxPayloadBytes),
    ];
    const identical = wholeNumber(identicalFailureThreshold);
    const noDelta = wholeNumber(noDeltaThreshold);
    const retention =
      retentionDays.trim() === "" ? null : wholeNumber(retentionDays);
    if (
      storageNumbers.some((value) => value === null) ||
      identical === null ||
      noDelta === null ||
      (retentionDays.trim() !== "" && retention === null)
    ) {
      setError(t("settings.runtimeEditor.validation"));
      return;
    }
    const [
      eventPageSizeValue,
      projectTreePageSizeValue,
      projectRefPageSizeValue,
      traceEventLimitValue,
      stageTelemetryLimitValue,
      maxPayloadBytesValue,
    ] = storageNumbers as number[];
    const input: UpdateFactorySettings = {
      storage: {
        eventPageSize: eventPageSizeValue,
        projectTreePageSize: projectTreePageSizeValue,
        projectRefPageSize: projectRefPageSizeValue,
        traceEventLimit: traceEventLimitValue,
        stageTelemetryLimit: stageTelemetryLimitValue,
        maxPayloadBytes: maxPayloadBytesValue,
        retentionDays: retention,
      },
      progress: {
        ...settings.progress,
        enabled: progressEnabled,
        identicalFailureThreshold: identical,
        noDeltaThreshold: noDelta,
        action: progressAction,
      },
      environmentBuilder: {
        defaultPlatform: defaultPlatform.trim(),
        platforms: platforms
          .split(",")
          .map((value) => value.trim())
          .filter((value) => value !== ""),
        ...(defaultNixpkgs.trim() === ""
          ? {}
          : { defaultNixpkgs: defaultNixpkgs.trim() }),
      },
    };
    setBusy(true);
    try {
      const next = await coreApi.updateRuntimeSettings(input);
      applySettings(next);
      setNotice(t("settings.runtimeEditor.saved"));
    } catch (cause) {
      setError(errorMessage(cause, t("settings.runtimeEditor.error")));
    } finally {
      setBusy(false);
    }
  }

  if (loading && settings === null && loadError === null) {
    return <LoadingState label={t("settings.runtimeEditor.loading")} />;
  }
  if (loadError !== null && settings === null) {
    return (
      <ErrorState
        title={t("settings.runtimeEditor.title")}
        message={loadError}
        action={
          <Button onClick={() => void load()}>{t("common.retry")}</Button>
        }
      />
    );
  }
  if (settings === null) {
    return (
      <EmptyState
        title={t("settings.runtimeEditor.title")}
        description={t("settings.runtimeEditor.loadError")}
      />
    );
  }

  return (
    <Panel className="settings-runtime-editor">
      <div className="section-heading">
        <h2>{t("settings.runtimeEditor.title")}</h2>
        <Badge tone="neutral">
          {t("settings.runtimeEditor.updated", {
            date: formatDate(settings.updatedAt),
          })}
        </Badge>
      </div>
      <p className="muted">{t("settings.runtimeEditor.description")}</p>

      {error && (
        <p className="ui-callout ui-callout--danger" role="alert">
          {error}
        </p>
      )}
      {notice && (
        <p className="notice" role="status">
          {notice}
        </p>
      )}

      <form className="settings-form" onSubmit={(event) => void save(event)}>
        <fieldset className="settings-runtime-section">
          <legend>{t("settings.runtimeEditor.storageTitle")}</legend>
          <div className="grid-2">
            <Input
              label={t("settings.runtimeEditor.eventPageSize")}
              value={eventPageSize}
              inputMode="numeric"
              onChange={(event) => setEventPageSize(event.target.value)}
            />
            <Input
              label={t("settings.runtimeEditor.projectTreePageSize")}
              value={projectTreePageSize}
              inputMode="numeric"
              onChange={(event) => setProjectTreePageSize(event.target.value)}
            />
            <Input
              label={t("settings.runtimeEditor.projectRefPageSize")}
              value={projectRefPageSize}
              inputMode="numeric"
              onChange={(event) => setProjectRefPageSize(event.target.value)}
            />
            <Input
              label={t("settings.runtimeEditor.traceEventLimit")}
              value={traceEventLimit}
              inputMode="numeric"
              onChange={(event) => setTraceEventLimit(event.target.value)}
            />
            <Input
              label={t("settings.runtimeEditor.stageTelemetryLimit")}
              value={stageTelemetryLimit}
              inputMode="numeric"
              onChange={(event) => setStageTelemetryLimit(event.target.value)}
            />
            <Input
              label={t("settings.runtimeEditor.maxPayloadBytes")}
              value={maxPayloadBytes}
              inputMode="numeric"
              onChange={(event) => setMaxPayloadBytes(event.target.value)}
            />
            <Input
              label={t("settings.runtimeEditor.retentionDays")}
              value={retentionDays}
              inputMode="numeric"
              placeholder={t("settings.runtimeEditor.unlimitedPlaceholder")}
              help={t("settings.runtimeEditor.retentionHelp")}
              onChange={(event) => setRetentionDays(event.target.value)}
            />
          </div>
        </fieldset>

        <fieldset className="settings-runtime-section">
          <legend>{t("settings.runtimeEditor.progressTitle")}</legend>
          <Checkbox
            label={t("settings.runtimeEditor.progressEnabled")}
            checked={progressEnabled}
            onChange={(event) => setProgressEnabled(event.target.checked)}
          />
          <div className="grid-2">
            <Input
              label={t("settings.runtimeEditor.identicalFailureThreshold")}
              value={identicalFailureThreshold}
              inputMode="numeric"
              onChange={(event) =>
                setIdenticalFailureThreshold(event.target.value)
              }
            />
            <Input
              label={t("settings.runtimeEditor.noDeltaThreshold")}
              value={noDeltaThreshold}
              inputMode="numeric"
              onChange={(event) => setNoDeltaThreshold(event.target.value)}
            />
            <Select
              label={t("settings.runtimeEditor.progressAction")}
              value={progressAction}
              onChange={(event) =>
                setProgressAction(event.target.value as ExecutionProgressAction)
              }
            >
              <option value="DIAGNOSE">
                {t("settings.runtimeEditor.actionDiagnose")}
              </option>
              <option value="ESCALATE">
                {t("settings.runtimeEditor.actionEscalate")}
              </option>
              <option value="PAUSE">
                {t("settings.runtimeEditor.actionPause")}
              </option>
            </Select>
          </div>
        </fieldset>

        <fieldset className="settings-runtime-section">
          <legend>{t("settings.runtimeEditor.environmentTitle")}</legend>
          <div className="grid-2">
            <Input
              label={t("settings.runtimeEditor.defaultPlatform")}
              value={defaultPlatform}
              onChange={(event) => setDefaultPlatform(event.target.value)}
            />
            <Input
              label={t("settings.runtimeEditor.platforms")}
              value={platforms}
              help={t("settings.runtimeEditor.platformsHelp")}
              onChange={(event) => setPlatforms(event.target.value)}
            />
            <Input
              label={t("settings.runtimeEditor.defaultNixpkgs")}
              value={defaultNixpkgs}
              help={t("settings.runtimeEditor.defaultNixpkgsHelp")}
              onChange={(event) => setDefaultNixpkgs(event.target.value)}
            />
          </div>
        </fieldset>

        <div className="row">
          <Button type="submit" variant="primary" disabled={busy}>
            {busy
              ? t("settings.runtimeEditor.saving")
              : t("settings.runtimeEditor.save")}
          </Button>
        </div>
      </form>
    </Panel>
  );
}
