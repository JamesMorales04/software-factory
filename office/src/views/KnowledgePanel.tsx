import { useCallback, useEffect, useState } from "react";
import { Link } from "react-router-dom";
import { Badge } from "../components/ui/Badge";
import { Button } from "../components/ui/Button";
import { Input, Textarea } from "../components/ui/Field";
import { LoadingState, Panel } from "../components/ui/Surface";
import {
  type AgenticKnowledgeResponse,
  type AgenticKnowledgeSource,
  coreApi,
  type KnowledgeGap,
  type KnowledgeGapRecord,
  type SkillGapRecord,
  type SkillRevision,
} from "../coreApi";
import { formatTimestamp, shortId } from "../format";
import { useI18n } from "../i18n";
import { errorText } from "../lib/errors";
import "./knowledge.css";

function revisionTone(revision: SkillRevision) {
  switch (revision.status) {
    case "ACTIVE":
      return "success" as const;
    case "CANDIDATE":
      return "attention" as const;
    default:
      return "danger" as const;
  }
}

function parseSources(packJson: string): AgenticKnowledgeSource[] {
  try {
    const parsed: unknown = JSON.parse(packJson);
    if (typeof parsed !== "object" || parsed === null) return [];
    const sources = (parsed as { sources?: unknown }).sources;
    return Array.isArray(sources) ? (sources as AgenticKnowledgeSource[]) : [];
  } catch {
    return [];
  }
}

function Sources({ sources }: { sources: AgenticKnowledgeSource[] }) {
  const { t } = useI18n();
  if (sources.length === 0) {
    return <p className="muted">{t("knowledge.readOnly")}</p>;
  }
  return (
    <ul className="knowledge-sources">
      {sources.map((source) => (
        <li key={`${source.url}:${source.title}`}>
          <a href={source.url} target="_blank" rel="noreferrer">
            {source.title}
          </a>
          <span className="muted">
            {source.kind}
            {source.reputation ? ` · ${source.reputation}` : ""}
            {source.benchmarkScore !== null &&
            source.benchmarkScore !== undefined
              ? ` · ${source.benchmarkScore}`
              : ""}
          </span>
          <p>{source.snippet}</p>
        </li>
      ))}
      <li className="muted">{t("knowledge.readOnly")}</li>
    </ul>
  );
}

function Gaps({
  knowledgeGaps,
  skillGaps,
}: {
  knowledgeGaps: KnowledgeGapRecord[] | null | undefined;
  skillGaps: SkillGapRecord[] | null | undefined;
}) {
  const { t } = useI18n();
  if (
    (knowledgeGaps === undefined || knowledgeGaps === null) &&
    (skillGaps === undefined || skillGaps === null)
  ) {
    return (
      <p className="muted" role="status">
        {t("knowledge.gaps.unavailable")}
      </p>
    );
  }
  return (
    <div className="knowledge-gaps">
      <h3>{t("skills.gaps.knowledge")}</h3>
      {knowledgeGaps === undefined || knowledgeGaps === null ? (
        <p className="muted" role="status">
          {t("knowledge.gaps.unavailable")}
        </p>
      ) : knowledgeGaps.length === 0 ? (
        <p className="muted">{t("skills.gaps.none")}</p>
      ) : (
        <ul className="knowledge-sources">
          {knowledgeGaps.map((gap) => (
            <li key={gap.id}>
              <strong>{gap.library}</strong>
              <p>
                {gap.reasons.length > 0
                  ? gap.reasons.join(" · ")
                  : t("agentRuntime.value.notRecorded")}
              </p>
              <p className="muted">
                {t("skills.gaps.query")}: {gap.query}
              </p>
              {gap.evidenceRefs.length > 0 && (
                <p className="muted">
                  {t("skills.gaps.evidence")}: {gap.evidenceRefs.join(", ")}
                </p>
              )}
            </li>
          ))}
        </ul>
      )}
      <h3>{t("skills.gaps.skills")}</h3>
      {skillGaps === undefined || skillGaps === null ? (
        <p className="muted" role="status">
          {t("knowledge.gaps.unavailable")}
        </p>
      ) : skillGaps.length === 0 ? (
        <p className="muted">{t("skills.gaps.none")}</p>
      ) : (
        <ul className="knowledge-sources">
          {skillGaps.map((gap) => (
            <li key={gap.id}>
              <strong>{gap.capability}</strong> <code>{gap.reason}</code>
              {gap.library && (
                <p className="muted">
                  {t("skills.gaps.library")}: {gap.library}
                </p>
              )}
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

export function KnowledgePanel({ requestId }: { requestId: string }) {
  const { t, locale } = useI18n();
  const [data, setData] = useState<AgenticKnowledgeResponse | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [library, setLibrary] = useState("");
  const [query, setQuery] = useState("");
  const [busy, setBusy] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [license, setLicense] = useState("");
  const [evidence, setEvidence] = useState("");
  const [lastGap, setLastGap] = useState<KnowledgeGap | null>(null);
  const [skillTechnology, setSkillTechnology] = useState("");
  const [authorError, setAuthorError] = useState<string | null>(null);

  const load = useCallback(async () => {
    try {
      const loaded = await coreApi.getAgenticKnowledge(requestId);
      setData(loaded);
      setSkillTechnology((current) => current || loaded.pack?.library || "");
      setError(null);
    } catch (cause) {
      setError(errorText(cause, t("knowledge.error.load")));
    }
  }, [requestId, t]);

  useEffect(() => {
    void load();
  }, [load]);

  const revisionEntry = data?.revisions?.[0] ?? null;
  const revision = revisionEntry?.revision ?? null;

  async function research() {
    if (!library.trim() || !query.trim()) {
      setActionError(t("knowledge.gap.required"));
      return;
    }
    setBusy("research");
    setActionError(null);
    setNotice(null);
    try {
      const result = await coreApi.researchAgenticKnowledge(
        requestId,
        library.trim(),
        query.trim(),
      );
      setLastGap(result.gap);
      await load();
      setNotice(t("knowledge.research.done"));
    } catch (cause) {
      setActionError(errorText(cause, t("knowledge.research.error")));
    } finally {
      setBusy(null);
    }
  }

  async function recordUse(outcome: "SUCCESS" | "FAILURE") {
    if (!revision) return;
    if (!evidence.trim()) {
      setActionError(t("knowledge.use.evidenceRequired"));
      return;
    }
    setBusy(outcome);
    setActionError(null);
    setNotice(null);
    try {
      await coreApi.recordAgenticSkillUse(revision.revisionId, {
        request_id: requestId,
        outcome,
        evidence: evidence.trim(),
      });
      await load();
      setEvidence("");
      setNotice(
        outcome === "SUCCESS"
          ? t("knowledge.use.success")
          : t("knowledge.use.failure"),
      );
    } catch (cause) {
      setActionError(errorText(cause, t("knowledge.use.error")));
    } finally {
      setBusy(null);
    }
  }

  async function reviewLicense() {
    if (!revision) return;
    if (!license.trim()) {
      setActionError(t("knowledge.license.required"));
      return;
    }
    setBusy("license");
    setActionError(null);
    try {
      await coreApi.reviewAgenticSkillLicense(
        revision.revisionId,
        license.trim(),
      );
      await load();
      setNotice(t("knowledge.license.done"));
    } catch (cause) {
      setActionError(errorText(cause, t("knowledge.license.error")));
    } finally {
      setBusy(null);
    }
  }

  async function authorSkill() {
    const technology = skillTechnology.trim().toLowerCase();
    if (technology === "") {
      setAuthorError(t("knowledge.author.required"));
      return;
    }
    setBusy("author");
    setAuthorError(null);
    setActionError(null);
    setNotice(null);
    try {
      const result = await coreApi.authorAgenticSkill(requestId, {
        technology,
      });
      await load();
      setNotice(
        t("knowledge.author.done", {
          id: result.revision.revisionId,
          status: result.revision.status,
        }),
      );
    } catch (cause) {
      setAuthorError(errorText(cause, t("knowledge.author.error")));
    } finally {
      setBusy(null);
    }
  }

  if (error) {
    return (
      <Panel>
        <p className="ui-callout ui-callout--danger" role="alert">
          {error}
        </p>
        <Button variant="secondary" onClick={() => void load()}>
          {t("knowledge.retry")}
        </Button>
      </Panel>
    );
  }
  if (!data) {
    return (
      <Panel>
        <LoadingState label={t("knowledge.loading")} />
      </Panel>
    );
  }

  const compatibility = revision
    ? [
        ...revision.compatibility.languages,
        ...revision.compatibility.frameworks,
        ...revision.compatibility.versions,
      ]
    : [];

  return (
    <Panel>
      <div className="section-heading">
        <h2>{t("knowledge.title")}</h2>
        {revision && (
          <Badge tone={revisionTone(revision)}>{revision.status}</Badge>
        )}
      </div>
      <p className="muted">{t("knowledge.description")}</p>
      <p className="ui-callout ui-callout--info">
        {t("skills.advisoryBoundary")}
      </p>

      {actionError && (
        <p className="ui-callout ui-callout--danger" role="alert">
          {actionError}
        </p>
      )}
      {notice && (
        <p className="notice" role="status">
          {notice}
        </p>
      )}

      <section aria-label={t("knowledge.gaps.title")}>
        <h3>{t("knowledge.gaps.title")}</h3>
        <Gaps knowledgeGaps={data.knowledgeGaps} skillGaps={data.skillGaps} />
        {lastGap && (
          <p className="muted">
            {t("knowledge.gaps.last", {
              library: lastGap.library,
              code: lastGap.reasons.join("; ") || "KNOWLEDGE_GAP",
            })}
          </p>
        )}
      </section>

      {data.inventory && (
        <div className="knowledge-inventory">
          <h3>{t("knowledge.explorer.title")}</h3>
          <p className="muted">
            {t("knowledge.explorer.manifests", {
              manifests: data.inventory.manifests.length
                ? data.inventory.manifests.join(", ")
                : t("knowledge.explorer.none"),
            })}
          </p>
          <p className="muted">
            {t("knowledge.explorer.libraries", {
              libraries: data.inventory.libraries.length
                ? data.inventory.libraries
                    .slice(0, 12)
                    .map((entry) => entry.name)
                    .join(", ")
                : t("knowledge.explorer.none"),
            })}
          </p>
        </div>
      )}

      {data.pack ? (
        <>
          <div className="knowledge-pack">
            <div>
              <h3>{data.pack.library}</h3>
              <p className="muted">
                {data.pack.libraryId} ·{" "}
                {t("knowledge.pack.digest", {
                  digest: shortId(data.pack.packSha256, 16),
                })}
              </p>
            </div>
            <a href={data.pack.sourceUrl} target="_blank" rel="noreferrer">
              {t("knowledge.pack.openSource")}
            </a>
          </div>
          <Sources sources={parseSources(data.pack.packJson)} />
          {revision && revisionEntry ? (
            <>
              <dl className="knowledge-facts">
                <div>
                  <dt>{t("knowledge.skill.revision")}</dt>
                  <dd>
                    <code>{revision.revisionId}</code>
                    {revision.supersedesRevisionId && (
                      <span className="muted">
                        {" "}
                        · {t("skills.supersedes")}{" "}
                        <code>{revision.supersedesRevisionId}</code>
                      </span>
                    )}
                  </dd>
                </div>
                <div>
                  <dt>{t("knowledge.skill.scope")}</dt>
                  <dd>{revision.scope}</dd>
                </div>
                <div>
                  <dt>{t("knowledge.skill.status")}</dt>
                  <dd>
                    {revision.status}
                    {revisionEntry.stale ? ` · ${t("skills.reviewDue")}` : ""}
                    {revisionEntry.expired ? ` · ${t("skills.expires")}` : ""}
                  </dd>
                </div>
                <div>
                  <dt>{t("knowledge.skill.reviewAfter")}</dt>
                  <dd>
                    {revision.reviewAfter
                      ? formatTimestamp(revision.reviewAfter, locale)
                      : t("skills.notScheduled")}
                  </dd>
                </div>
                <div>
                  <dt>{t("knowledge.skill.provenance")}</dt>
                  <dd>{revision.provenance}</dd>
                </div>
                <div>
                  <dt>{t("knowledge.skill.license")}</dt>
                  <dd>
                    {revision.license} ·{" "}
                    {revisionEntry.licenseReviewed ? "REVIEWED" : "UNREVIEWED"}
                  </dd>
                </div>
                <div>
                  <dt>{t("knowledge.skill.contentHash")}</dt>
                  <dd>
                    <code title={revision.contentSha256}>
                      {shortId(revision.contentSha256, 16)}
                    </code>
                  </dd>
                </div>
                <div>
                  <dt>{t("skills.compatibility")}</dt>
                  <dd>
                    {compatibility.length > 0
                      ? compatibility.join(", ")
                      : t("skills.none")}
                  </dd>
                </div>
              </dl>
              <div className="knowledge-sources">
                <h3>{t("skills.sources")}</h3>
                {revision.sourceRefs.length === 0 ? (
                  <p className="muted">{t("skills.sources.none")}</p>
                ) : (
                  <ul>
                    {revision.sourceRefs.map((source) => (
                      <li key={`${source.sourceRef}:${source.sha256}`}>
                        <code>{source.sourceRef}</code>
                        <span className="muted">
                          {" "}
                          · <code>{shortId(source.sha256, 12)}</code>
                        </span>
                      </li>
                    ))}
                  </ul>
                )}
              </div>
              <div className="knowledge-actions">
                <Textarea
                  label={t("knowledge.use.evidence")}
                  value={evidence}
                  onChange={(event) => setEvidence(event.target.value)}
                  rows={2}
                />
                <Button
                  variant="secondary"
                  size="sm"
                  busy={busy === "SUCCESS"}
                  disabled={busy !== null}
                  onClick={() => void recordUse("SUCCESS")}
                >
                  {t("knowledge.use.successAction")}
                </Button>
                <Button
                  variant="secondary"
                  size="sm"
                  busy={busy === "FAILURE"}
                  disabled={busy !== null}
                  onClick={() => void recordUse("FAILURE")}
                >
                  {t("knowledge.use.failureAction")}
                </Button>
              </div>
              <div className="knowledge-actions">
                <Input
                  label={t("knowledge.license.label")}
                  value={license}
                  onChange={(event) => setLicense(event.target.value)}
                  placeholder="MIT"
                />
                <Button
                  variant="secondary"
                  size="sm"
                  busy={busy === "license"}
                  disabled={busy !== null}
                  onClick={() => void reviewLicense()}
                >
                  {t("knowledge.license.action")}
                </Button>
                <Link
                  className="button button--secondary button--md"
                  to="/skills"
                >
                  {t("knowledge.openRegistry")}
                </Link>
              </div>
            </>
          ) : (
            <p className="muted" role="status">
              {t("knowledge.skill.missing")}
            </p>
          )}
          <section
            className="knowledge-author"
            aria-label={t("knowledge.author.title")}
          >
            <h3>{t("knowledge.author.title")}</h3>
            <p className="muted">{t("knowledge.author.description")}</p>
            {authorError && (
              <p className="ui-callout ui-callout--danger" role="alert">
                {authorError}
              </p>
            )}
            <div className="knowledge-actions">
              <Input
                label={t("knowledge.author.technology")}
                value={skillTechnology}
                onChange={(event) => setSkillTechnology(event.target.value)}
                placeholder="rust"
                maxLength={64}
              />
              <Button
                size="sm"
                busy={busy === "author"}
                disabled={busy !== null}
                onClick={() => void authorSkill()}
              >
                {busy === "author"
                  ? t("knowledge.author.authoring")
                  : t("knowledge.author.action")}
              </Button>
            </div>
          </section>
          <section
            className="knowledge-research"
            aria-label={t("knowledge.research.title")}
          >
            <h3>{t("knowledge.research.title")}</h3>
            <p className="muted">{t("knowledge.research.description")}</p>
            <div className="knowledge-actions">
              <Input
                label={t("knowledge.gap.library")}
                value={library}
                onChange={(event) => setLibrary(event.target.value)}
                placeholder="cargo"
              />
              <Textarea
                label={t("knowledge.gap.query")}
                value={query}
                onChange={(event) => setQuery(event.target.value)}
                rows={2}
                placeholder={t("knowledge.gap.queryPlaceholder")}
              />
              <Button
                size="sm"
                busy={busy === "research"}
                disabled={busy !== null}
                onClick={() => void research()}
              >
                {busy === "research"
                  ? t("knowledge.research.researching")
                  : t("knowledge.gap.action")}
              </Button>
            </div>
          </section>
        </>
      ) : (
        <div className="knowledge-gap">
          <p className="muted">{t("knowledge.gap.description")}</p>
          <div className="knowledge-actions">
            <Input
              label={t("knowledge.gap.library")}
              value={library}
              onChange={(event) => setLibrary(event.target.value)}
              placeholder="chrono"
            />
            <Textarea
              label={t("knowledge.gap.query")}
              value={query}
              onChange={(event) => setQuery(event.target.value)}
              rows={2}
              placeholder={t("knowledge.gap.queryPlaceholder")}
            />
            <Button
              size="sm"
              busy={busy === "research"}
              disabled={busy !== null}
              onClick={() => void research()}
            >
              {t("knowledge.gap.action")}
            </Button>
          </div>
        </div>
      )}
    </Panel>
  );
}
