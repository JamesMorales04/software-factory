import { useCallback, useEffect, useRef, useState } from "react";
import { CoreApiError, coreApi, type OpenSpecReadModel } from "../../coreApi";
import { useI18n } from "../../i18n";
import { errorText, isNotFound } from "../../lib/errors";
import { Badge } from "../ui/Badge";
import { Button } from "../ui/Button";
import { Checkbox } from "../ui/Field";
import { LoadingState, Panel } from "../ui/Surface";

function describeError(cause: unknown, fallback: string): string {
  if (cause instanceof CoreApiError) {
    return cause.code
      ? `${errorText(cause, fallback)} (${cause.code})`
      : errorText(cause, fallback);
  }
  return errorText(cause, fallback);
}

/**
 * Read-only OpenSpec projection reported by Core plus the explicit archive
 * transition. Core owns validation and archive state; Office only displays the
 * exact latest projection and binds archive to its change id, revision and
 * artifact digest.
 */
export function OpenSpecPanel({ requestId }: { requestId: string }) {
  const { t } = useI18n();
  const [model, setModel] = useState<OpenSpecReadModel | null>(null);
  const [loading, setLoading] = useState(true);
  const [notFound, setNotFound] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [confirmArchive, setConfirmArchive] = useState(false);
  const [archiving, setArchiving] = useState(false);
  const loadSeq = useRef(0);
  const requestRef = useRef(requestId);
  requestRef.current = requestId;

  const load = useCallback(async () => {
    const seq = ++loadSeq.current;
    setLoading(true);
    setError(null);
    setActionError(null);
    try {
      const next = await coreApi.getAgenticOpenSpec(requestId);
      if (seq !== loadSeq.current) return;
      setModel(next);
      setNotFound(false);
      setConfirmArchive(false);
    } catch (cause) {
      if (seq !== loadSeq.current) return;
      setModel(null);
      if (isNotFound(cause)) {
        setNotFound(true);
      } else {
        setNotFound(false);
        setError(describeError(cause, t("openspec.error.load")));
      }
    } finally {
      if (seq === loadSeq.current) setLoading(false);
    }
  }, [requestId, t]);

  useEffect(() => {
    setModel(null);
    setLoading(true);
    setNotFound(false);
    setError(null);
    setActionError(null);
    setNotice(null);
    setConfirmArchive(false);
    setArchiving(false);
    void load();
    return () => {
      loadSeq.current += 1;
    };
  }, [load]);

  async function archive() {
    if (
      model === null ||
      model.archived ||
      !model.validated ||
      !confirmArchive ||
      archiving
    ) {
      return;
    }
    const requestIdSnapshot = requestId;
    setArchiving(true);
    setActionError(null);
    setNotice(null);
    try {
      const outcome = await coreApi.archiveAgenticOpenSpec(requestIdSnapshot, {
        changeId: model.changeId,
        revision: model.revision,
        artifactContentSha256: model.artifactContentSha256,
      });
      if (requestRef.current !== requestIdSnapshot) return;
      setConfirmArchive(false);
      setNotice(
        outcome.alreadyArchived
          ? t("openspec.archiveAlready")
          : t("openspec.archiveSuccess", { path: outcome.archivePath }),
      );
      await load();
    } catch (cause) {
      if (requestRef.current !== requestIdSnapshot) return;
      setActionError(describeError(cause, t("openspec.error.action")));
    } finally {
      if (requestRef.current === requestIdSnapshot) setArchiving(false);
    }
  }

  return (
    <Panel
      className="request-panel request-openspec"
      data-testid="openspec-panel"
    >
      <div className="section-heading">
        <h2>{t("openspec.title")}</h2>
        {model && (
          <>
            <Badge tone={model.validated ? "success" : "attention"}>
              {t(
                model.validated
                  ? "openspec.validatedYes"
                  : "openspec.validatedNo",
              )}
            </Badge>
            <Badge tone={model.archived ? "neutral" : "info"}>
              {t(
                model.archived ? "openspec.archivedYes" : "openspec.archivedNo",
              )}
            </Badge>
          </>
        )}
      </div>
      <p className="muted">{t("openspec.description")}</p>

      {actionError && (
        <p className="ui-callout ui-callout--danger" role="alert">
          {t("openspec.error.action")} {actionError}
        </p>
      )}
      {notice && (
        <p className="notice" role="status">
          {notice}
        </p>
      )}

      {loading && !model ? (
        <LoadingState label={t("openspec.loading")} />
      ) : error ? (
        <>
          <p className="ui-callout ui-callout--danger" role="alert">
            {t("openspec.error.load")} {error}
          </p>
          <div className="request-form-actions">
            <Button
              variant="secondary"
              busy={loading}
              disabled={loading}
              onClick={() => void load()}
            >
              {t("openspec.refresh")}
            </Button>
          </div>
        </>
      ) : notFound ? (
        <>
          <p className="ui-callout ui-callout--info" role="status">
            {t("openspec.empty")}
          </p>
          <div className="request-form-actions">
            <Button
              variant="secondary"
              busy={loading}
              disabled={loading}
              onClick={() => void load()}
            >
              {t("openspec.refresh")}
            </Button>
          </div>
        </>
      ) : model ? (
        <>
          <dl className="request-facts">
            <div>
              <dt>{t("openspec.changeId")}</dt>
              <dd>
                <code>{model.changeId}</code>
              </dd>
            </div>
            <div>
              <dt>{t("openspec.changePath")}</dt>
              <dd>
                <code>{model.changePath}</code>
              </dd>
            </div>
            <div>
              <dt>{t("openspec.revision")}</dt>
              <dd>{model.revision}</dd>
            </div>
            <div>
              <dt>{t("openspec.validated")}</dt>
              <dd>
                {t(
                  model.validated
                    ? "openspec.validatedYes"
                    : "openspec.validatedNo",
                )}
              </dd>
            </div>
            <div>
              <dt>{t("openspec.archived")}</dt>
              <dd>
                {t(
                  model.archived
                    ? "openspec.archivedYes"
                    : "openspec.archivedNo",
                )}
              </dd>
            </div>
            <div>
              <dt>{t("openspec.artifactDigest")}</dt>
              <dd>
                <code title={model.artifactContentSha256}>
                  {model.artifactContentSha256}
                </code>
              </dd>
            </div>
            <div>
              <dt>{t("openspec.proposalSha")}</dt>
              <dd>
                <code title={model.hashes.proposalSha256}>
                  {model.hashes.proposalSha256}
                </code>
              </dd>
            </div>
            <div>
              <dt>{t("openspec.specsSha")}</dt>
              <dd>
                <code title={model.hashes.specsSha256}>
                  {model.hashes.specsSha256}
                </code>
              </dd>
            </div>
            <div>
              <dt>{t("openspec.designSha")}</dt>
              <dd>
                <code title={model.hashes.designSha256}>
                  {model.hashes.designSha256 || "—"}
                </code>
              </dd>
            </div>
            <div>
              <dt>{t("openspec.tasksSha")}</dt>
              <dd>
                <code title={model.hashes.tasksSha256}>
                  {model.hashes.tasksSha256}
                </code>
              </dd>
            </div>
          </dl>

          <section className="request-openspec-files">
            <h3>{t("openspec.manifest")}</h3>
            {model.manifest.artifacts.length === 0 ? (
              <p className="muted">{t("common.notRecorded")}</p>
            ) : (
              <ul className="request-value-list">
                {model.manifest.artifacts.map((artifact) => (
                  <li key={artifact.path}>
                    <code>{artifact.path}</code>{" "}
                    <code className="muted">{artifact.sha256}</code>
                  </li>
                ))}
              </ul>
            )}
            <h3>{t("openspec.files")}</h3>
            {model.files.length === 0 ? (
              <p className="muted">{t("common.notRecorded")}</p>
            ) : (
              <ul className="request-value-list">
                {model.files.map((file) => (
                  <li key={file.path}>
                    <code>{file.path}</code>{" "}
                    <code className="muted">{file.sha256}</code>
                  </li>
                ))}
              </ul>
            )}
          </section>

          {!model.validated && !model.archived && (
            <p className="ui-callout ui-callout--attention" role="status">
              {t("openspec.notValidated")}
            </p>
          )}
          {model.archived && (
            <p className="muted">{t("openspec.archivedNotice")}</p>
          )}

          <div className="request-form-actions">
            <Button
              variant="secondary"
              busy={loading}
              disabled={loading || archiving}
              onClick={() => void load()}
            >
              {t("openspec.refresh")}
            </Button>
            {!model.archived && (
              <>
                <Checkbox
                  label={t("openspec.archiveConfirm")}
                  checked={confirmArchive}
                  disabled={!model.validated || archiving || loading}
                  onChange={(event) => setConfirmArchive(event.target.checked)}
                />
                <Button
                  variant="danger"
                  busy={archiving}
                  disabled={
                    !model.validated || !confirmArchive || archiving || loading
                  }
                  onClick={() => void archive()}
                >
                  {archiving ? t("openspec.archiving") : t("openspec.archive")}
                </Button>
              </>
            )}
          </div>
        </>
      ) : null}
    </Panel>
  );
}
