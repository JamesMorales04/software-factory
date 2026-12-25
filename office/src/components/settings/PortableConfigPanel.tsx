import { useRef, useState } from "react";
import { CoreApiError, coreApi } from "../../coreApi";
import { useI18n } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { Button } from "../ui/Button";
import { Checkbox } from "../ui/Field";
import { Panel } from "../ui/Surface";

type PortableSummary = Record<string, unknown> | undefined;

function count(summary: PortableSummary, key: string): number {
  const value = summary?.[key];
  return typeof value === "number" ? value : 0;
}

function exportCount(config: Record<string, unknown>, key: string): number {
  const value = config[key];
  return Array.isArray(value) ? value.length : 0;
}

function readFileText(file: File): Promise<string> {
  if (typeof file.text === "function") return file.text();
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result ?? ""));
    reader.onerror = () => reject(reader.error ?? new Error("read failed"));
    reader.readAsText(file);
  });
}

function portableError(cause: unknown): {
  message: string;
  code: string | null;
} {
  if (cause instanceof CoreApiError) {
    return { message: cause.message, code: cause.code };
  }
  if (cause instanceof Error) {
    return { message: cause.message, code: null };
  }
  return { message: String(cause), code: null };
}

/**
 * Browser-facing portable configuration export/validate/import. The exported
 * document contains clear local secrets and never includes work state; the UI
 * never renders the raw document or logs secret values.
 */
export function PortableConfigPanel({
  onImported,
}: {
  onImported?: () => void;
}) {
  const { t } = useI18n();
  const fileInputRef = useRef<HTMLInputElement>(null);
  const [raw, setRaw] = useState<string | null>(null);
  const [fileName, setFileName] = useState<string>("");
  const [fileSize, setFileSize] = useState<number>(0);
  const [confirmed, setConfirmed] = useState(false);
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [errorCode, setErrorCode] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  function clearFeedback() {
    setError(null);
    setErrorCode(null);
    setNotice(null);
  }

  function hintFor(code: string | null): string {
    switch (code) {
      case "CONFIG_UNKNOWN_FIELD":
        return t("settings.portable.hint.unknownField");
      case "CONFIG_SCHEMA_UNSUPPORTED":
        return t("settings.portable.hint.schema");
      case "CONFIG_IMPORT_CONFLICT":
        return t("settings.portable.hint.conflict");
      case "CONFIG_PROJECT_SOURCE_INVALID":
        return t("settings.portable.hint.projectSource");
      case "ROLE_ROUTE_MISSING":
      case "LEAD_ROUTE_REQUIRED":
        return t("settings.portable.hint.route");
      default:
        return t("settings.portable.hint.generic");
    }
  }

  async function chooseFile(file: File | undefined) {
    clearFeedback();
    setConfirmed(false);
    if (!file) {
      setRaw(null);
      setFileName("");
      setFileSize(0);
      return;
    }
    try {
      const text = await readFileText(file);
      setRaw(text);
      setFileName(file.name);
      setFileSize(file.size);
    } catch (cause) {
      setRaw(null);
      setFileName("");
      setFileSize(0);
      setError(errorMessage(cause, t("settings.portable.readError")));
    }
  }

  async function exportConfig() {
    clearFeedback();
    setBusy("export");
    try {
      const config = await coreApi.exportPortableConfig();
      const blob = new Blob([JSON.stringify(config, null, 2)], {
        type: "application/json",
      });
      if (typeof URL.createObjectURL === "function") {
        const url = URL.createObjectURL(blob);
        const anchor = document.createElement("a");
        anchor.href = url;
        anchor.download = "factory.local.json";
        document.body.appendChild(anchor);
        anchor.click();
        anchor.remove();
        window.setTimeout(() => URL.revokeObjectURL(url), 0);
      }
      setNotice(
        t("settings.portable.exported", {
          providers: exportCount(config, "providers"),
          profiles: exportCount(config, "executionProfiles"),
          projects: exportCount(config, "projects"),
        }),
      );
    } catch (cause) {
      const failure = portableError(cause);
      setError(`${errorMessage(cause, t("settings.portable.exportError"))}`);
      setErrorCode(failure.code);
    } finally {
      setBusy(null);
    }
  }

  async function validateConfig() {
    clearFeedback();
    if (raw === null) {
      setError(t("settings.portable.noFile"));
      return;
    }
    setBusy("validate");
    try {
      const result = await coreApi.validatePortableConfig(raw);
      if (!result.valid) {
        setError(result.error ?? t("settings.portable.validateError"));
        setErrorCode(result.code ?? null);
        return;
      }
      setNotice(
        t("settings.portable.valid", {
          providers: count(result.summary, "providers"),
          profiles: count(result.summary, "executionProfiles"),
          projects: count(result.summary, "projects"),
        }),
      );
    } catch (cause) {
      const failure = portableError(cause);
      setError(errorMessage(cause, t("settings.portable.validateError")));
      setErrorCode(failure.code);
    } finally {
      setBusy(null);
    }
  }

  async function importConfig() {
    clearFeedback();
    if (raw === null) {
      setError(t("settings.portable.noFile"));
      return;
    }
    if (!confirmed) {
      setError(t("settings.portable.confirmRequired"));
      return;
    }
    setBusy("import");
    try {
      const result = await coreApi.importPortableConfig(raw);
      if (!result.imported) {
        setError(result.error ?? t("settings.portable.importError"));
        setErrorCode(result.code ?? null);
        return;
      }
      setNotice(
        t("settings.portable.imported", {
          id: result.importId ?? "—",
          hash: (result.contentSha256 ?? "—").slice(0, 16),
          providers: count(result.summary, "providers"),
          profiles: count(result.summary, "executionProfiles"),
          projects: count(result.summary, "projects"),
        }),
      );
      setConfirmed(false);
      onImported?.();
    } catch (cause) {
      const failure = portableError(cause);
      setError(errorMessage(cause, t("settings.portable.importError")));
      setErrorCode(failure.code);
    } finally {
      setBusy(null);
    }
  }

  return (
    <Panel className="settings-portable-config">
      <div className="section-heading">
        <h2>{t("settings.portable.title")}</h2>
      </div>
      <p className="muted">{t("settings.portable.description")}</p>
      <p className="ui-callout ui-callout--attention" role="note">
        {t("settings.portable.secretWarning")}
      </p>

      {error && (
        <div className="ui-callout ui-callout--danger" role="alert">
          <p>{error}</p>
          <p className="muted">{hintFor(errorCode)}</p>
          {errorCode && (
            <p className="muted">
              <code>{errorCode}</code>
            </p>
          )}
        </div>
      )}
      {notice && (
        <p className="notice" role="status">
          {notice}
        </p>
      )}

      <div className="settings-portable-actions">
        <Button
          type="button"
          variant="secondary"
          disabled={busy !== null}
          onClick={() => void exportConfig()}
        >
          {busy === "export"
            ? t("settings.portable.exporting")
            : t("settings.portable.export")}
        </Button>
      </div>

      <div className="settings-portable-import">
        <label className="ui-field-label" htmlFor="portable-config-file">
          {t("settings.portable.fileLabel")}
        </label>
        <input
          ref={fileInputRef}
          id="portable-config-file"
          type="file"
          accept=".json,application/json"
          onChange={(event) => {
            void chooseFile(event.target.files?.[0]);
          }}
        />
        <span className="ui-field-help">{t("settings.portable.fileHelp")}</span>
        {fileName !== "" && (
          <p className="muted" role="status">
            {t("settings.portable.fileSelected", {
              name: fileName,
              size: fileSize,
            })}
          </p>
        )}
        <div className="row">
          <Button
            type="button"
            variant="secondary"
            disabled={busy !== null || raw === null}
            onClick={() => void validateConfig()}
          >
            {busy === "validate"
              ? t("settings.portable.validating")
              : t("settings.portable.validate")}
          </Button>
        </div>
        <Checkbox
          label={t("settings.portable.confirmImport")}
          checked={confirmed}
          disabled={busy !== null || raw === null}
          onChange={(event) => setConfirmed(event.target.checked)}
        />
        <div className="row">
          <Button
            type="button"
            variant="danger"
            disabled={busy !== null || raw === null}
            onClick={() => void importConfig()}
          >
            {busy === "import"
              ? t("settings.portable.importing")
              : t("settings.portable.import")}
          </Button>
        </div>
      </div>
    </Panel>
  );
}
