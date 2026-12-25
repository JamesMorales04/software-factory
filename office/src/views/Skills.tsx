import { useCallback, useEffect, useState } from "react";
import { Badge } from "../components/ui/Badge";
import { Button } from "../components/ui/Button";
import { Checkbox, Input } from "../components/ui/Field";
import {
  EmptyState,
  ErrorState,
  LoadingState,
  PageHeader,
  Panel,
} from "../components/ui/Surface";
import {
  type AgenticSkillPolicy,
  type AgenticSkillRegistryEntry,
  coreApi,
  type KnowledgeGapRecord,
  type SkillGapRecord,
  type SkillRefreshPackStatus,
  type SkillRefreshStatus,
  type SkillRevision,
} from "../coreApi";
import { formatTimestamp, shortId } from "../format";
import { useI18n } from "../i18n";
import { errorText } from "../lib/errors";
import "./knowledge.css";

interface GapProjection {
  knowledge: KnowledgeGapRecord[] | null;
  skills: SkillGapRecord[] | null;
}

function scopeTone(scope: string) {
  switch (scope) {
    case "GLOBAL":
      return "attention" as const;
    case "PROJECT":
      return "success" as const;
    default:
      return "info" as const;
  }
}

function statusTone(status: SkillRevision["status"]) {
  switch (status) {
    case "ACTIVE":
      return "success" as const;
    case "CANDIDATE":
      return "attention" as const;
    default:
      return "danger" as const;
  }
}

function packTone(state: SkillRefreshPackStatus["state"]) {
  switch (state) {
    case "FRESH":
      return "success" as const;
    case "REFRESHABLE":
    case "DUE":
      return "attention" as const;
    case "STALE":
    case "MISSING":
      return "danger" as const;
  }
}

function verifiedSuccesses(entry: AgenticSkillRegistryEntry): number {
  return entry.uses.filter((use) => use.outcome === "SUCCESS" && use.verified)
    .length;
}

function failedUses(entry: AgenticSkillRegistryEntry): number {
  return entry.uses.filter((use) => use.outcome !== "SUCCESS").length;
}

function licenseLabel(
  revision: SkillRevision,
  licenseReviewed: boolean,
  t: ReturnType<typeof useI18n>["t"],
  locale: ReturnType<typeof useI18n>["locale"],
): string {
  const reviewed = licenseReviewed
    ? t("skills.license.reviewed")
    : t("skills.license.unreviewed");
  const reviewedAt = revision.licenseReviewedAt
    ? ` · ${formatTimestamp(revision.licenseReviewedAt, locale)}${
        revision.licenseReviewedBy ? ` (${revision.licenseReviewedBy})` : ""
      }`
    : "";
  return `${revision.license} · ${reviewed}${reviewedAt}`;
}

function compatibilityLabel(revision: SkillRevision): string {
  const parts = [
    ...revision.compatibility.languages,
    ...revision.compatibility.frameworks,
    ...revision.compatibility.versions,
  ];
  return parts.length === 0 ? "" : parts.join(", ");
}

function promotionBlockedReason(
  entry: AgenticSkillRegistryEntry,
  t: ReturnType<typeof useI18n>["t"],
): string | null {
  const { revision } = entry;
  if (revision.status !== "ACTIVE") {
    return t("skills.promote.blocked.status");
  }
  if (verifiedSuccesses(entry) < 2) {
    return t("skills.promote.blocked.uses");
  }
  if (!entry.licenseReviewed) {
    return t("skills.promote.blocked.license");
  }
  if (entry.stale) {
    return t("skills.promote.blocked.review");
  }
  if (
    entry.expired ||
    (revision.expiresAt && revision.expiresAt <= new Date().toISOString())
  ) {
    return t("skills.promote.blocked.expired");
  }
  return null;
}

function GapLists({ gaps }: { gaps: GapProjection | undefined }) {
  const { t } = useI18n();
  if (gaps === undefined || (gaps.knowledge === null && gaps.skills === null)) {
    return (
      <p className="muted" role="status">
        {t("skills.gaps.unavailable")}
      </p>
    );
  }
  return (
    <div className="knowledge-gaps">
      <h3>{t("skills.gaps.knowledge")}</h3>
      {gaps.knowledge === null ? (
        <p className="muted" role="status">
          {t("skills.gaps.unavailable")}
        </p>
      ) : gaps.knowledge.length === 0 ? (
        <p className="muted">{t("skills.gaps.none")}</p>
      ) : (
        <ul className="knowledge-sources">
          {gaps.knowledge.map((gap) => (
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
              {gap.manifestVersion && (
                <p className="muted">
                  {t("skills.gaps.library")}: {gap.manifestVersion}
                </p>
              )}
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
      {gaps.skills === null ? (
        <p className="muted" role="status">
          {t("skills.gaps.unavailable")}
        </p>
      ) : gaps.skills.length === 0 ? (
        <p className="muted">{t("skills.gaps.none")}</p>
      ) : (
        <ul className="knowledge-sources">
          {gaps.skills.map((gap) => (
            <li key={gap.id}>
              <strong>{gap.capability}</strong> <code>{gap.reason}</code>
              {gap.library && (
                <p className="muted">
                  {t("skills.gaps.library")}: {gap.library}
                </p>
              )}
              {gap.workUnitId && (
                <p className="muted">
                  {t("skills.gaps.query")}: {gap.workUnitId}
                </p>
              )}
              {gap.candidateRevisionIds.length > 0 && (
                <p className="muted">
                  {t("skills.gaps.evidence")}:{" "}
                  {gap.candidateRevisionIds.join(", ")}
                </p>
              )}
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

export function Skills() {
  const { t, formatDate, locale } = useI18n();
  const [entries, setEntries] = useState<AgenticSkillRegistryEntry[] | null>(
    null,
  );
  const [gaps, setGaps] = useState<GapProjection | undefined>(undefined);
  const [refresh, setRefresh] = useState<SkillRefreshStatus | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [licenses, setLicenses] = useState<Record<string, string>>({});
  const [reasons, setReasons] = useState<Record<string, string>>({});
  const [ownerApproved, setOwnerApproved] = useState<Record<string, boolean>>(
    {},
  );
  const [policy, setPolicy] = useState<AgenticSkillPolicy | null>(null);
  const [policyAllowed, setPolicyAllowed] = useState("");
  const [policyDenied, setPolicyDenied] = useState("");
  const [policyBusy, setPolicyBusy] = useState(false);
  const [policyNotice, setPolicyNotice] = useState<string | null>(null);
  const [policyError, setPolicyError] = useState<string | null>(null);

  const load = useCallback(async () => {
    try {
      const [result, refreshStatus, policyResult] = await Promise.all([
        coreApi.listAgenticSkills(),
        coreApi.getSkillRefreshStatus(),
        coreApi.getAgenticSkillPolicy(),
      ]);
      setEntries(result.revisions ?? []);
      setGaps({
        knowledge: result.knowledgeGaps ?? null,
        skills: result.skillGaps ?? null,
      });
      setRefresh(refreshStatus);
      setPolicy(policyResult.policy);
      setPolicyAllowed(policyResult.policy.allowedLicenses.join(", "));
      setPolicyDenied(policyResult.policy.deniedLicenses.join(", "));
      setError(null);
    } catch (cause) {
      setError(errorText(cause, t("skills.error.load")));
    }
  }, [t]);

  useEffect(() => {
    void load();
  }, [load]);

  async function act(
    id: string,
    name: string,
    action: () => Promise<unknown>,
    success: string,
  ) {
    setBusy(`${id}:${name}`);
    setActionError(null);
    setNotice(null);
    try {
      await action();
      await load();
      setNotice(success);
    } catch (cause) {
      setActionError(errorText(cause, t("skills.error.action")));
    } finally {
      setBusy(null);
    }
  }

  async function reviewLicense(revision: SkillRevision) {
    const license = licenses[revision.revisionId]?.trim();
    if (!license) {
      setActionError(t("skills.license.required"));
      return;
    }
    await act(
      revision.revisionId,
      "license",
      () => coreApi.reviewAgenticSkillLicense(revision.revisionId, license),
      t("skills.license.done"),
    );
  }

  async function promote(revision: SkillRevision, scope: "PROJECT" | "GLOBAL") {
    await act(
      revision.revisionId,
      `promote-${scope}`,
      () =>
        coreApi.promoteAgenticSkill(revision.revisionId, {
          scope,
          owner_approved: ownerApproved[revision.revisionId] === true,
          confirm: true,
        }),
      scope === "GLOBAL"
        ? t("skills.promote.globalDone")
        : t("skills.promote.projectDone"),
    );
  }

  async function revoke(revision: SkillRevision) {
    const reason = reasons[revision.revisionId]?.trim();
    if (!reason) {
      setActionError(t("skills.revoke.required"));
      return;
    }
    await act(
      revision.revisionId,
      "revoke",
      () => coreApi.revokeAgenticSkill(revision.revisionId, reason),
      t("skills.revoke.done"),
    );
  }

  async function runRefresh() {
    setBusy("refresh");
    setActionError(null);
    setNotice(null);
    try {
      const result = await coreApi.runSkillRefresh();
      await load();
      setNotice(
        t("skills.refresh.done", {
          queued: String(result.report.queued.length),
          blocked: String(result.report.blocked.length),
        }),
      );
    } catch (cause) {
      setActionError(errorText(cause, t("skills.error.action")));
    } finally {
      setBusy(null);
    }
  }

  async function activate(revision: SkillRevision) {
    await act(
      revision.revisionId,
      "activate",
      () =>
        coreApi.activateAgenticSkill(revision.revisionId, { confirm: true }),
      t("skills.activate.done"),
    );
  }

  function parseLicenses(raw: string): string[] {
    return raw
      .split(",")
      .map((value) => value.trim())
      .filter((value) => value !== "");
  }

  async function savePolicy() {
    if (!policy) return;
    setPolicyBusy(true);
    setPolicyError(null);
    setPolicyNotice(null);
    try {
      const result = await coreApi.updateAgenticSkillPolicy({
        expected_revision: policy.revision,
        allowed_licenses: parseLicenses(policyAllowed),
        denied_licenses: parseLicenses(policyDenied),
      });
      setPolicy(result.policy);
      setPolicyAllowed(result.policy.allowedLicenses.join(", "));
      setPolicyDenied(result.policy.deniedLicenses.join(", "));
      setPolicyNotice(
        t("skills.policy.saved", { revision: String(result.policy.revision) }),
      );
    } catch (cause) {
      setPolicyError(errorText(cause, t("skills.policy.error")));
    } finally {
      setPolicyBusy(false);
    }
  }

  if (error) {
    return (
      <div className="page">
        <PageHeader
          title={t("skills.title")}
          description={t("skills.description")}
        />
        <ErrorState
          message={error}
          action={
            <Button variant="secondary" onClick={() => void load()}>
              {t("skills.retry")}
            </Button>
          }
        />
      </div>
    );
  }
  if (!entries) {
    return (
      <div className="page">
        <PageHeader
          title={t("skills.title")}
          description={t("skills.description")}
        />
        <LoadingState label={t("skills.loading")} />
      </div>
    );
  }

  const nonFreshPacks =
    refresh?.packs.filter((pack) => pack.state !== "FRESH") ?? [];

  return (
    <div className="page">
      <PageHeader
        title={t("skills.title")}
        description={t("skills.description")}
      />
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
      <Panel className="skills-card" data-testid="skill-policy">
        <div className="section-heading">
          <div>
            <h2>{t("skills.policy.title")}</h2>
            <p className="muted">{t("skills.policy.description")}</p>
          </div>
          {policy && (
            <Badge tone="neutral">
              {t("skills.policy.revision", {
                revision: String(policy.revision),
              })}
            </Badge>
          )}
        </div>
        {policyError && (
          <p className="ui-callout ui-callout--danger" role="alert">
            {policyError}
          </p>
        )}
        {policyNotice && (
          <p className="notice" role="status">
            {policyNotice}
          </p>
        )}
        <div className="knowledge-actions">
          <Input
            label={t("skills.policy.allowed")}
            value={policyAllowed}
            onChange={(event) => setPolicyAllowed(event.target.value)}
            help={t("skills.policy.allowedHelp")}
          />
          <Input
            label={t("skills.policy.denied")}
            value={policyDenied}
            onChange={(event) => setPolicyDenied(event.target.value)}
            help={t("skills.policy.deniedHelp")}
          />
          <Button
            size="sm"
            busy={policyBusy}
            disabled={
              policyBusy || policy === null || policyAllowed.trim() === ""
            }
            onClick={() => void savePolicy()}
          >
            {t("skills.policy.save")}
          </Button>
        </div>
      </Panel>
      <Panel className="skills-card">
        <div className="section-heading">
          <div>
            <h2>{t("skills.gaps.title")}</h2>
            <p className="muted">{t("skills.gaps.description")}</p>
          </div>
        </div>
        <GapLists gaps={gaps} />
      </Panel>
      <Panel className="skills-card">
        <div className="section-heading">
          <div>
            <h2>{t("skills.refresh.title")}</h2>
            <p className="muted">{t("skills.refresh.description")}</p>
          </div>
          <Button
            variant="secondary"
            size="sm"
            busy={busy === "refresh"}
            disabled={busy !== null}
            onClick={() => void runRefresh()}
          >
            {t("skills.refresh.action")}
          </Button>
        </div>
        {refresh ? (
          <>
            <dl className="knowledge-facts">
              <div>
                <dt>{t("skills.refresh.interval")}</dt>
                <dd>
                  {t("skills.refresh.hours", {
                    hours: String(Math.round(refresh.intervalSeconds / 3600)),
                  })}
                </dd>
              </div>
              <div>
                <dt>{t("skills.refresh.lastRun")}</dt>
                <dd>
                  {refresh.lastRunAt
                    ? formatDate(refresh.lastRunAt)
                    : t("skills.refresh.never")}
                </dd>
              </div>
              <div>
                <dt>{t("skills.refresh.nextRun")}</dt>
                <dd>
                  {refresh.nextRunAt
                    ? formatDate(refresh.nextRunAt)
                    : t("skills.refresh.notScheduled")}
                </dd>
              </div>
              <div>
                <dt>{t("skills.refresh.due")}</dt>
                <dd>{refresh.due}</dd>
              </div>
              <div>
                <dt>{t("skills.refresh.blocked")}</dt>
                <dd>{refresh.blocked}</dd>
              </div>
              <div>
                <dt>{t("skills.refresh.nextWindow")}</dt>
                <dd>
                  {t("skills.refresh.nextWindowValue", {
                    checked: String(refresh.projectsChecked),
                    total: String(refresh.projectTotal),
                  })}
                </dd>
              </div>
              <div>
                <dt>{t("skills.refresh.nextWindowDeferred")}</dt>
                <dd>{refresh.projectsSkipped}</dd>
              </div>
            </dl>
            {refresh.projectsSkipped > 0 && (
              <p className="muted">
                {t("skills.refresh.nextWindowNote", {
                  checked: String(refresh.projectsChecked),
                  total: String(refresh.projectTotal),
                  skipped: String(refresh.projectsSkipped),
                })}
              </p>
            )}
            {refresh.lastOutcome && (
              <p className="muted">
                {t("skills.refresh.lastPassProjects", {
                  checked: String(refresh.lastOutcome.projectsChecked),
                  total: String(refresh.lastOutcome.projectTotal),
                  skipped: String(refresh.lastOutcome.projectsSkipped),
                })}
              </p>
            )}
            {refresh.lastError && (
              <p className="ui-callout ui-callout--danger" role="alert">
                {refresh.lastError}
              </p>
            )}
            {nonFreshPacks.length === 0 ? (
              <p className="muted">
                {t("skills.refresh.allFresh", {
                  count: String(refresh.packs.length),
                })}
              </p>
            ) : (
              <div className="skills-pack-list">
                {nonFreshPacks.map((pack) => (
                  <div className="skills-pack" key={pack.technology}>
                    <div>
                      <strong>{pack.technology}</strong>
                      <p className="muted">{pack.reason}</p>
                      <p className="muted">
                        {t("skills.license.label")}:{" "}
                        {pack.license ?? t("skills.none")} ·{" "}
                        {pack.licenseReviewed
                          ? t("skills.license.reviewed")
                          : t("skills.license.unreviewed")}
                      </p>
                      {pack.supersedesRevisionId && (
                        <p className="muted">
                          {t("skills.supersedes")}:{" "}
                          <code>{pack.supersedesRevisionId}</code>
                        </p>
                      )}
                      {pack.revisionId && (
                        <p className="muted">
                          {t("skills.status")}:{" "}
                          {pack.status ?? t("agentRuntime.value.notRecorded")} ·{" "}
                          {t("skills.scope")}:{" "}
                          {pack.scope ?? t("agentRuntime.value.notRecorded")}
                        </p>
                      )}
                    </div>
                    <div className="skills-badges">
                      <Badge tone={packTone(pack.state)}>{pack.state}</Badge>
                      {pack.blocking && (
                        <Badge tone="danger">
                          {t("skills.refresh.blocked")}
                        </Badge>
                      )}
                      {pack.reviewAfter && (
                        <span className="muted">
                          {t("skills.refresh.reviewAfter", {
                            date: formatDate(pack.reviewAfter),
                          })}
                        </span>
                      )}
                    </div>
                  </div>
                ))}
              </div>
            )}
            {refresh.lastOutcome && (
              <p className="muted">
                {t("skills.refresh.lastOutcome", {
                  queued: String(refresh.lastOutcome.queued.length),
                  blocked: String(refresh.lastOutcome.blocked.length),
                })}
              </p>
            )}
            {refresh.truncated && (
              <p className="muted">{t("skills.refresh.truncated")}</p>
            )}
          </>
        ) : (
          <p className="muted">{t("skills.refresh.unavailable")}</p>
        )}
      </Panel>
      <p className="ui-callout ui-callout--info">{t("skills.immutableNote")}</p>
      {entries.length === 0 ? (
        <EmptyState
          title={t("skills.empty.title")}
          description={t("skills.empty.description")}
        />
      ) : (
        <div className="skills-list">
          {entries.map((entry) => {
            const { revision } = entry;
            const promotionReason = promotionBlockedReason(entry, t);
            const inactive =
              revision.status === "REVOKED" ||
              revision.status === "EXPIRED" ||
              entry.expired;
            const compatibility = compatibilityLabel(revision);
            return (
              <Panel
                key={revision.revisionId}
                className="skills-card"
                data-testid={`skill-revision-${revision.revisionId}`}
              >
                <div className="section-heading">
                  <div>
                    <h2>{revision.name}</h2>
                    <p className="muted">
                      <code>{revision.skillId}</code> ·{" "}
                      <code>{revision.revisionId}</code>
                    </p>
                    <p className="muted">{revision.description}</p>
                    <p className="muted">{revision.provenance}</p>
                  </div>
                  <div className="skills-badges">
                    <Badge tone={scopeTone(revision.scope)}>
                      {revision.scope}
                    </Badge>
                    <Badge tone={statusTone(revision.status)}>
                      {revision.status}
                    </Badge>
                    {entry.stale && (
                      <Badge tone="danger">{t("skills.reviewDue")}</Badge>
                    )}
                    {entry.expired && (
                      <Badge tone="danger">{t("skills.expires")}</Badge>
                    )}
                  </div>
                </div>
                <dl className="knowledge-facts">
                  <div>
                    <dt>{t("skills.scope")}</dt>
                    <dd>{revision.scope}</dd>
                  </div>
                  <div>
                    <dt>{t("skills.status")}</dt>
                    <dd>{revision.status}</dd>
                  </div>
                  <div>
                    <dt>{t("skills.contentHash")}</dt>
                    <dd>
                      <code title={revision.contentSha256}>
                        {shortId(revision.contentSha256, 16)}
                      </code>
                    </dd>
                  </div>
                  <div>
                    <dt>{t("skills.uses")}</dt>
                    <dd>
                      {verifiedSuccesses(entry)} / {failedUses(entry)} (
                      {entry.uses.length})
                    </dd>
                  </div>
                  <div>
                    <dt>{t("skills.license.label")}</dt>
                    <dd>
                      {licenseLabel(revision, entry.licenseReviewed, t, locale)}
                    </dd>
                  </div>
                  <div>
                    <dt>{t("skills.freshness")}</dt>
                    <dd>
                      {t("skills.reviewAfter", {
                        date: formatTimestamp(revision.reviewAfter, locale),
                      })}
                      {entry.stale ? ` · ${t("skills.reviewDue")}` : ""}
                    </dd>
                  </div>
                  <div>
                    <dt>{t("skills.createdAt")}</dt>
                    <dd>{formatTimestamp(revision.createdAt, locale)}</dd>
                  </div>
                  <div>
                    <dt>{t("skills.supersedes")}</dt>
                    <dd>
                      {revision.supersedesRevisionId ? (
                        <code>{revision.supersedesRevisionId}</code>
                      ) : (
                        t("skills.initialRevision")
                      )}
                    </dd>
                  </div>
                  <div>
                    <dt>{t("skills.compatibility")}</dt>
                    <dd>
                      {compatibility.length > 0
                        ? compatibility
                        : t("skills.none")}
                    </dd>
                  </div>
                  {revision.expiresAt && (
                    <div>
                      <dt>{t("skills.expires")}</dt>
                      <dd>{formatTimestamp(revision.expiresAt, locale)}</dd>
                    </div>
                  )}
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
                  <Input
                    label={t("skills.license.input")}
                    value={licenses[revision.revisionId] ?? ""}
                    onChange={(event) =>
                      setLicenses((current) => ({
                        ...current,
                        [revision.revisionId]: event.target.value,
                      }))
                    }
                    placeholder="MIT"
                  />
                  <Button
                    variant="secondary"
                    size="sm"
                    busy={busy === `${revision.revisionId}:license`}
                    disabled={busy !== null || inactive}
                    onClick={() => void reviewLicense(revision)}
                  >
                    {t("skills.license.action")}
                  </Button>
                  <Button
                    variant="secondary"
                    size="sm"
                    busy={busy === `${revision.revisionId}:review`}
                    disabled={busy !== null || inactive}
                    onClick={() =>
                      void act(
                        revision.revisionId,
                        "review",
                        () => coreApi.reviewAgenticSkill(revision.revisionId),
                        t("skills.review.done"),
                      )
                    }
                  >
                    {t("skills.review.action")}
                  </Button>
                </div>
                {revision.status === "CANDIDATE" && (
                  <div className="knowledge-actions">
                    <Button
                      size="sm"
                      busy={busy === `${revision.revisionId}:activate`}
                      disabled={busy !== null || !entry.licenseReviewed}
                      onClick={() => void activate(revision)}
                    >
                      {t("skills.activate.action")}
                    </Button>
                    <p className="muted">
                      {entry.licenseReviewed
                        ? t("skills.activate.ready")
                        : t("skills.activate.licenseRequired")}
                    </p>
                  </div>
                )}
                {revision.scope === "RUN" && (
                  <>
                    <Button
                      size="sm"
                      busy={busy === `${revision.revisionId}:promote-PROJECT`}
                      disabled={busy !== null || promotionReason !== null}
                      onClick={() => void promote(revision, "PROJECT")}
                    >
                      {t("skills.promote.project")}
                    </Button>
                    {promotionReason && (
                      <p className="muted">{promotionReason}</p>
                    )}
                  </>
                )}
                {revision.scope === "PROJECT" && (
                  <>
                    <Checkbox
                      label={t("skills.promote.owner")}
                      checked={ownerApproved[revision.revisionId] === true}
                      onChange={(event) =>
                        setOwnerApproved((current) => ({
                          ...current,
                          [revision.revisionId]: event.target.checked,
                        }))
                      }
                    />
                    <Button
                      size="sm"
                      busy={busy === `${revision.revisionId}:promote-GLOBAL`}
                      disabled={
                        busy !== null ||
                        ownerApproved[revision.revisionId] !== true ||
                        promotionReason !== null
                      }
                      onClick={() => void promote(revision, "GLOBAL")}
                    >
                      {t("skills.promote.global")}
                    </Button>
                    {promotionReason && (
                      <p className="muted">{promotionReason}</p>
                    )}
                  </>
                )}
                <div className="knowledge-actions">
                  <Input
                    label={t("skills.revoke.reason")}
                    value={reasons[revision.revisionId] ?? ""}
                    onChange={(event) =>
                      setReasons((current) => ({
                        ...current,
                        [revision.revisionId]: event.target.value,
                      }))
                    }
                  />
                  <Button
                    variant="danger"
                    size="sm"
                    busy={busy === `${revision.revisionId}:revoke`}
                    disabled={busy !== null || inactive}
                    onClick={() => void revoke(revision)}
                  >
                    {t("skills.revoke.action")}
                  </Button>
                </div>
              </Panel>
            );
          })}
        </div>
      )}
    </div>
  );
}
