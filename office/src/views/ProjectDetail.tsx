import { ArrowLeft, RefreshCw, Wrench } from "lucide-react";
import { useEffect, useState } from "react";
import { Link, useParams } from "react-router-dom";
import { DeliveryPolicyEditor } from "../components/office/DeliveryPolicyEditor";
import { StatusBadge } from "../components/office/StatusBadge";
import { Badge, type BadgeTone } from "../components/ui/Badge";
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
  type AutonomyCharter,
  CoreApiError,
  coreApi,
  type DocumentationBaseline,
  type ProjectConfig,
  type ProjectDiscoveryRecord,
  type ProjectSummary,
  type ProjectSyncStatus,
} from "../coreApi";
import { shortId } from "../format";
import { useI18n } from "../i18n";

function errorMessage(cause: unknown, fallback: string): string {
  if (cause instanceof CoreApiError) return cause.message;
  if (cause instanceof Error && cause.message !== "") return cause.message;
  return fallback;
}

function isNotFound(cause: unknown): boolean {
  return cause instanceof CoreApiError && cause.status === 404;
}

const INACTIVE_CAMPAIGN_STATUSES = new Set([
  "CANCELLED",
  "FAILED",
  "COMPLETED",
  "ACCEPTED",
  "REJECTED",
]);

function healthTone(health: ProjectSummary["github"]["health"]): BadgeTone {
  if (health === "CONNECTED") return "success";
  if (health === "REVOKED") return "danger";
  if (health === "NOT_CONNECTED") return "attention";
  return "muted";
}

type ProjectConfigSource = Pick<
  ProjectConfig,
  | "allowedPaths"
  | "excludedPaths"
  | "capabilities"
  | "qualityProfile"
  | "licensePolicy"
  | "documentationBaseline"
  | "platforms"
  | "active"
>;

interface ProjectConfigForm {
  allowedPaths: string;
  excludedPaths: string;
  capabilities: string;
  qualityKinds: string;
  qualityTags: string;
  licenseAllowed: string;
  licenseDenied: string;
  allowUnfree: boolean;
  documentationBaseline: string;
  platforms: string;
  active: boolean;
}

function baselineText(value: DocumentationBaseline | undefined): string {
  if (value === undefined) return "none";
  if (typeof value === "string") return value;
  return JSON.stringify(value);
}

function parseBaseline(value: string): DocumentationBaseline {
  const trimmed = value.trim();
  if (
    trimmed === "" ||
    trimmed === "none" ||
    trimmed === "minimal" ||
    trimmed === "standard"
  ) {
    return trimmed === "" ? "none" : trimmed;
  }
  try {
    return JSON.parse(trimmed) as DocumentationBaseline;
  } catch {
    return "none";
  }
}

function listText(values: string[]): string {
  return values.join(", ");
}

function parseList(value: string): string[] {
  return value
    .split(",")
    .map((item) => item.trim())
    .filter(Boolean);
}

function formFromConfig(config: ProjectConfigSource): ProjectConfigForm {
  return {
    allowedPaths: listText(config.allowedPaths),
    excludedPaths: listText(config.excludedPaths),
    capabilities: listText(config.capabilities),
    qualityKinds: listText(config.qualityProfile.requiredKinds),
    qualityTags: listText(config.qualityProfile.requiredTags),
    licenseAllowed: listText(config.licensePolicy.allowed),
    licenseDenied: listText(config.licensePolicy.denied),
    allowUnfree: config.licensePolicy.allowUnfree,
    documentationBaseline: baselineText(config.documentationBaseline),
    platforms: listText(config.platforms ?? []),
    active: config.active,
  };
}

const EMPTY_CONFIG_FORM: ProjectConfigForm = {
  allowedPaths: "",
  excludedPaths: "",
  capabilities: "",
  qualityKinds: "",
  qualityTags: "",
  licenseAllowed: "",
  licenseDenied: "",
  allowUnfree: false,
  documentationBaseline: "none",
  platforms: "",
  active: true,
};

export function ProjectDetail() {
  const { projectId = "" } = useParams();
  const { t, formatDate } = useI18n();
  const [summary, setSummary] = useState<ProjectSummary | null>(null);
  const [discovery, setDiscovery] = useState<ProjectDiscoveryRecord | null>(
    null,
  );
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [sync, setSync] = useState<ProjectSyncStatus | null>(null);
  const [syncing, setSyncing] = useState(false);
  const [configuring, setConfiguring] = useState(false);
  const [configForm, setConfigForm] =
    useState<ProjectConfigForm>(EMPTY_CONFIG_FORM);
  const [savingPolicy, setSavingPolicy] = useState(false);
  const [charter, setCharter] = useState<AutonomyCharter | null>(null);
  const [charterError, setCharterError] = useState<string | null>(null);
  const [savingCharter, setSavingCharter] = useState(false);

  async function reloadSummary() {
    const [nextSummary, nextDiscovery, nextSync] = await Promise.all([
      coreApi.getProjectSummary(projectId),
      coreApi.getProjectDiscovery(projectId).catch(() => ({
        discovery: null,
        current_base_commit: "",
        stale: false,
      })),
      coreApi.getProjectSync(projectId).catch(() => null),
    ]);
    return { nextSummary, nextDiscovery, nextSync };
  }

  useEffect(() => {
    let mounted = true;
    async function load() {
      setLoading(true);
      setError(null);
      try {
        const [nextSummary, nextDiscovery, nextSync] = await Promise.all([
          coreApi.getProjectSummary(projectId),
          coreApi.getProjectDiscovery(projectId).catch(() => ({
            discovery: null,
            current_base_commit: "",
            stale: false,
          })),
          coreApi.getProjectSync(projectId).catch(() => null),
        ]);
        if (!mounted) return;
        setSummary(nextSummary);
        setDiscovery(nextDiscovery.discovery);
        setSync(nextSync);
        setConfigForm(formFromConfig(nextSummary.config));
      } catch (cause) {
        if (mounted) {
          setError(errorMessage(cause, t("projects.detail.error")));
        }
      } finally {
        if (mounted) setLoading(false);
      }
    }
    void load();
    return () => {
      mounted = false;
    };
  }, [projectId, t]);

  useEffect(() => {
    let mounted = true;
    setCharter(null);
    setCharterError(null);
    coreApi
      .getAutonomyCharter(projectId)
      .then((next) => {
        if (mounted) {
          setCharter(next);
          setCharterError(null);
        }
      })
      .catch((cause: unknown) => {
        if (!mounted) return;
        if (isNotFound(cause)) {
          setCharter(null);
          setCharterError(null);
        } else {
          setCharterError(
            errorMessage(cause, t("projects.detail.charterLoadError")),
          );
        }
      });
    return () => {
      mounted = false;
    };
  }, [projectId, t]);

  async function saveCharter() {
    if (!summary) return;
    setSavingCharter(true);
    setNotice(null);
    setCharterError(null);
    try {
      const next = await coreApi.saveAutonomyCharter(projectId, {
        scopeSummary: summary.project.name.trim() || summary.project.id,
        excludedPaths: summary.config.excludedPaths,
        budgets: charter?.budgets ?? {
          maxCostMicros: null,
          maxWallClockSecs: null,
          maxRepairCycles: null,
          maxToolInstalls: null,
        },
        allowedExternalEffects: ["open_pr"],
        reservedActions: [
          "merge_protected_branch",
          "deployment",
          "data_deletion",
          "secret_access",
          "spend_over_budget",
        ],
      });
      setCharter(next);
      try {
        const reloaded = await coreApi.getAutonomyCharter(projectId);
        setCharter(reloaded ?? next);
        setCharterError(null);
      } catch (cause) {
        if (isNotFound(cause)) {
          setCharter(next);
          setCharterError(null);
        } else {
          setCharter(next);
          setCharterError(
            errorMessage(cause, t("projects.detail.charterLoadError")),
          );
        }
      }
      setNotice(t("projects.detail.charterSaved"));
    } catch (cause) {
      setCharterError(
        errorMessage(cause, t("projects.detail.charterSaveError")),
      );
    } finally {
      setSavingCharter(false);
    }
  }

  async function configureProject() {
    setConfiguring(true);
    setError(null);
    setNotice(null);
    try {
      await coreApi.configureProject(projectId);
      const { nextSummary, nextDiscovery, nextSync } = await reloadSummary();
      setSummary(nextSummary);
      setDiscovery(nextDiscovery.discovery);
      setSync(nextSync);
      setConfigForm(formFromConfig(nextSummary.config));
      setNotice(t("projects.detail.configured"));
    } catch (cause) {
      setError(errorMessage(cause, t("projects.detail.configureError")));
    } finally {
      setConfiguring(false);
    }
  }

  async function updateSync() {
    setSyncing(true);
    setError(null);
    setNotice(null);
    try {
      const next = await coreApi.syncProject(projectId);
      setSync(next);
      if (next.state === "FETCH_ERROR") {
        setError(
          t("projects.detail.syncError", {
            error: next.lastError ?? "unknown",
          }),
        );
        return;
      }
      const { nextSummary, nextDiscovery, nextSync } = await reloadSummary();
      setSummary(nextSummary);
      setDiscovery(nextDiscovery.discovery);
      setSync(nextSync ?? next);
      setConfigForm(formFromConfig(nextSummary.config));
      if (next.state === "BEHIND") {
        setNotice(t("projects.detail.syncBehindNotice"));
      } else if (next.state === "DIVERGED") {
        setNotice(t("projects.detail.syncDiverged"));
      } else if (next.state === "LOCAL_ONLY") {
        setNotice(t("projects.detail.syncLocalOnly"));
      } else {
        setNotice(t("projects.detail.syncUpdated"));
      }
    } catch (cause) {
      setError(errorMessage(cause, t("projects.detail.syncError")));
    } finally {
      setSyncing(false);
    }
  }

  async function savePolicy() {
    if (!summary) return;
    setSavingPolicy(true);
    setError(null);
    setNotice(null);
    try {
      const next = await coreApi.updateProjectConfig(projectId, {
        expectedRevision: summary.config.revision,
        allowedPaths: parseList(configForm.allowedPaths),
        excludedPaths: parseList(configForm.excludedPaths),
        capabilities: parseList(configForm.capabilities),
        qualityProfile: {
          requiredKinds: parseList(configForm.qualityKinds),
          requiredTags: parseList(configForm.qualityTags),
        },
        licensePolicy: {
          allowed: parseList(configForm.licenseAllowed),
          denied: parseList(configForm.licenseDenied),
          allowUnfree: configForm.allowUnfree,
        },
        documentationBaseline: parseBaseline(configForm.documentationBaseline),
        platforms: parseList(configForm.platforms),
        planning: summary.config.planning ?? {},
        active: configForm.active,
      });
      setSummary({
        ...summary,
        config: {
          revision: next.revision,
          configHash: next.configHash,
          allowedPaths: next.allowedPaths,
          excludedPaths: next.excludedPaths,
          capabilities: next.capabilities,
          qualityProfile: next.qualityProfile,
          licensePolicy: next.licensePolicy,
          documentationBaseline: next.documentationBaseline,
          platforms: next.platforms,
          planning: next.planning,
          active: next.active,
          updatedAt: next.updatedAt,
        },
      });
      setConfigForm(formFromConfig(next));
      setNotice(t("projects.detail.policySaved"));
    } catch (cause) {
      setError(errorMessage(cause, t("projects.detail.policyError")));
    } finally {
      setSavingPolicy(false);
    }
  }

  if (loading) {
    return <LoadingState label={t("projects.detail.loading")} />;
  }
  if (error && !summary) {
    return (
      <ErrorState
        title={t("projects.detail.errorTitle")}
        message={error}
        action={
          <Link className="ui-button ui-button--secondary" to="/projects">
            {t("projects.detail.back")}
          </Link>
        }
      />
    );
  }
  if (!summary) {
    return (
      <EmptyState
        title={t("projects.detail.notFound")}
        action={<Link to="/projects">{t("projects.detail.back")}</Link>}
      />
    );
  }

  const project = summary.project;
  const binding = summary.github.binding;
  const activeCampaigns = summary.campaigns.active.filter(
    (campaign) => !INACTIVE_CAMPAIGN_STATUSES.has(campaign.effectiveStatus),
  );
  const ownerRepo =
    binding?.repo_full_name ||
    (project.source_kind === "github"
      ? project.source_url
          .replace(/^https:\/\/github\.com\//, "")
          .replace(/\.git$/, "")
      : "");

  return (
    <div className="projects-workspace project-detail">
      <Link className="project-detail-back" to="/projects">
        <ArrowLeft size={16} aria-hidden="true" /> {t("projects.detail.back")}
      </Link>
      <PageHeader
        title={project.name}
        description={
          ownerRepo ||
          project.remote_origin ||
          t("projects.detail.localRepository")
        }
        meta={
          <>
            <Badge tone="neutral">
              {project.source_kind === "github"
                ? "GitHub"
                : project.source_kind === "git"
                  ? "Git URL"
                  : "Local"}
            </Badge>
            {project.source_visibility && (
              <Badge tone="muted">{project.source_visibility}</Badge>
            )}
            <Badge tone={healthTone(summary.github.health)}>
              {summary.github.health}
            </Badge>
            {summary.config.active ? (
              <Badge tone="success">{t("projects.detail.active")}</Badge>
            ) : (
              <Badge tone="muted">{t("projects.detail.inactive")}</Badge>
            )}
          </>
        }
        actions={
          <div className="project-actions">
            <Button
              variant="primary"
              onClick={() => void configureProject()}
              disabled={configuring}
            >
              {configuring
                ? t("projects.detail.configuring")
                : t("projects.detail.configure")}
            </Button>
            <Button
              variant="secondary"
              onClick={() => void updateSync()}
              disabled={syncing}
            >
              <RefreshCw size={16} aria-hidden="true" />{" "}
              {syncing
                ? t("projects.detail.syncing")
                : t("projects.detail.syncUpdate")}
            </Button>
            <Link
              className="ui-button ui-button--secondary ui-button--md"
              to={`/projects/${encodeURIComponent(project.id)}/files`}
            >
              {t("projects.detail.browseFiles")}
            </Link>
          </div>
        }
      />
      {error && (
        <p className="error" role="alert">
          {error}
        </p>
      )}
      {notice && (
        <p className="notice" role="status">
          {notice}
        </p>
      )}

      <div className="project-detail-grid">
        <Panel>
          <h2>{t("projects.detail.sourceTitle")}</h2>
          <dl className="project-facts">
            <dt>{t("projects.detail.sourceUrl")}</dt>
            <dd>
              <code>{project.source_url || "—"}</code>
            </dd>
            <dt>{t("projects.detail.defaultBranch")}</dt>
            <dd>
              <code>{project.default_branch || "—"}</code>
            </dd>
            <dt>{t("projects.detail.baseCommit")}</dt>
            <dd>
              <code title={project.base_commit}>
                {shortId(project.base_commit, 12)}
              </code>
            </dd>
            <dt>{t("projects.detail.created")}</dt>
            <dd>{formatDate(project.created_at)}</dd>
            <dt>{t("projects.detail.lastActivity")}</dt>
            <dd>
              {project.last_activity_at
                ? formatDate(project.last_activity_at)
                : t("projects.detail.noActivity")}
            </dd>
            <dt>{t("projects.detail.remoteOrigin")}</dt>
            <dd>
              <code>{project.remote_origin || "—"}</code>
            </dd>
          </dl>
        </Panel>

        <Panel data-testid="project-sync">
          <h2>{t("projects.detail.syncTitle")}</h2>
          {sync ? (
            <>
              <dl className="project-facts">
                <dt>{t("projects.detail.syncState")}</dt>
                <dd>
                  <Badge
                    tone={
                      sync.state === "UP_TO_DATE"
                        ? "success"
                        : sync.state === "BEHIND" || sync.state === "DIVERGED"
                          ? "attention"
                          : sync.state === "FETCH_ERROR"
                            ? "danger"
                            : "muted"
                    }
                  >
                    {sync.state}
                  </Badge>
                </dd>
                <dt>{t("projects.detail.syncRemote")}</dt>
                <dd>
                  <code>{sync.remoteUrl || "—"}</code>
                </dd>
                <dt>{t("projects.detail.syncBranch")}</dt>
                <dd>
                  <code>{sync.branch}</code>
                </dd>
                <dt>{t("projects.detail.syncLocalBase")}</dt>
                <dd>
                  <code title={sync.localBaseCommit}>
                    {shortId(sync.localBaseCommit, 12)}
                  </code>
                </dd>
                <dt>{t("projects.detail.syncRemoteCommit")}</dt>
                <dd>
                  <code title={sync.remoteCommit ?? ""}>
                    {sync.remoteCommit ? shortId(sync.remoteCommit, 12) : "—"}
                  </code>
                </dd>
                <dt>{t("projects.detail.syncLastFetched")}</dt>
                <dd>
                  {sync.lastFetchedAt
                    ? formatDate(sync.lastFetchedAt)
                    : t("projects.detail.syncNever")}
                </dd>
              </dl>
              {sync.state === "LOCAL_ONLY" && (
                <p className="muted">{t("projects.detail.syncLocalOnly")}</p>
              )}
              {sync.lastError && (
                <p className="error" role="alert">
                  {t("projects.detail.syncError", {
                    error: sync.lastError,
                  })}
                </p>
              )}
            </>
          ) : (
            <p className="muted">{t("projects.detail.syncNever")}</p>
          )}
        </Panel>

        <Panel>
          <h2>{t("projects.detail.connection")}</h2>
          <div className="project-connection">
            <Badge tone={healthTone(summary.github.health)}>
              {summary.github.health}
            </Badge>
            {summary.github.health === "NOT_APPLICABLE" ? (
              <span className="muted">
                {t("projects.detail.connectionNotApplicable")}
              </span>
            ) : (
              <>
                {summary.github.connection.login && (
                  <span>
                    {t("projects.detail.login", {
                      login: summary.github.connection.login,
                    })}
                  </span>
                )}
                {summary.github.connection.configured && (
                  <>
                    <span className="muted">
                      {summary.github.connection.scopes_reported
                        ? t("projects.detail.scopes", {
                            scopes:
                              summary.github.connection.scopes.join(", ") ||
                              "none",
                          })
                        : t("projects.detail.scopesUnreported")}
                    </span>
                    <span className="muted">
                      {t("projects.detail.connectionRevision", {
                        revision: summary.github.connection.revision,
                      })}
                    </span>
                  </>
                )}
              </>
            )}
          </div>
          {binding ? (
            <dl className="project-facts">
              <dt>{t("projects.detail.binding")}</dt>
              <dd>
                <code>{binding.repo_full_name}</code>
              </dd>
              <dt>{t("projects.detail.boundAt")}</dt>
              <dd>{formatDate(binding.bound_at)}</dd>
              <dt>{t("projects.detail.sync")}</dt>
              <dd>
                <Badge
                  tone={
                    summary.github.sync_state?.status === "OK"
                      ? "success"
                      : summary.github.sync_state?.status === "NEVER_SYNCED"
                        ? "muted"
                        : "attention"
                  }
                >
                  {summary.github.sync_state?.status ?? "NEVER_SYNCED"}
                </Badge>{" "}
                <span className="muted">
                  {summary.github.sync_state?.detail ||
                    t("projects.detail.notSynced")}
                </span>
              </dd>
            </dl>
          ) : (
            <p className="muted">{t("projects.detail.notBound")}</p>
          )}
          {summary.github.health !== "NOT_APPLICABLE" && (
            <p className="muted">{summary.github.connection.detail}</p>
          )}
        </Panel>

        <Panel>
          <h2>{t("projects.detail.activityTitle")}</h2>
          <p className="muted">
            {t("projects.detail.activeCampaigns", {
              count: activeCampaigns.length,
            })}
          </p>
          {activeCampaigns.length === 0 ? (
            <p className="muted">{t("projects.detail.noActiveCampaigns")}</p>
          ) : (
            <ul className="project-activity-list">
              {activeCampaigns.map((campaign) => (
                <li key={campaign.id}>
                  <Link to={`/campaigns/${encodeURIComponent(campaign.id)}`}>
                    {campaign.objective}
                  </Link>{" "}
                  <StatusBadge status={campaign.effectiveStatus} />
                  <div className="muted project-clamp">
                    <code>{shortId(campaign.id)}</code>
                  </div>
                </li>
              ))}
            </ul>
          )}
          <p className="muted">
            {t("projects.detail.pendingDecisions", {
              count: summary.pending_decision_count,
            })}
          </p>
          {summary.pending_decisions.length === 0 ? (
            <p className="muted">{t("projects.detail.noPendingDecisions")}</p>
          ) : (
            <ul className="project-activity-list">
              {summary.pending_decisions.map((decision) => (
                <li key={decision.id}>
                  {decision.target.startsWith("/") ? (
                    <Link to={decision.target}>{decision.title}</Link>
                  ) : (
                    <span>{decision.title}</span>
                  )}
                  <div className="muted project-clamp">{decision.detail}</div>
                </li>
              ))}
            </ul>
          )}
        </Panel>

        <Panel>
          <h2>{t("projects.detail.configTitle")}</h2>
          <p className="muted">{t("projects.detail.configDescription")}</p>
          <dl className="project-facts">
            <dt>{t("projects.detail.configRevision")}</dt>
            <dd>{summary.config.revision}</dd>
            <dt>{t("projects.detail.allowedPaths")}</dt>
            <dd>
              {summary.config.allowedPaths.length === 0 ||
              (summary.config.allowedPaths.length === 1 &&
                summary.config.allowedPaths[0] === ".")
                ? t("projects.detail.allowedPathsSummaryAll")
                : summary.config.allowedPaths.join(", ")}
            </dd>
            <dt>{t("projects.detail.excludedPaths")}</dt>
            <dd>
              {summary.config.excludedPaths.length > 0
                ? summary.config.excludedPaths.join(", ")
                : t("projects.detail.summaryNone")}
            </dd>
            <dt>{t("projects.detail.capabilities")}</dt>
            <dd>
              {summary.config.capabilities.length === 0 ? (
                <span className="muted">
                  {t("projects.detail.noCapabilities")}
                </span>
              ) : (
                <div className="project-capabilities">
                  {summary.config.capabilities.map((capability) => (
                    <Badge key={capability} tone="info">
                      {capability}
                    </Badge>
                  ))}
                </div>
              )}
            </dd>
            <dt>{t("projects.detail.qualityProfile")}</dt>
            <dd>
              <div>
                {t("projects.detail.summaryKinds", {
                  value:
                    summary.config.qualityProfile.requiredKinds.length > 0
                      ? summary.config.qualityProfile.requiredKinds.join(", ")
                      : t("projects.detail.summaryNone"),
                })}
              </div>
              <div>
                {t("projects.detail.summaryTags", {
                  value:
                    summary.config.qualityProfile.requiredTags.length > 0
                      ? summary.config.qualityProfile.requiredTags.join(", ")
                      : t("projects.detail.summaryNone"),
                })}
              </div>
            </dd>
            <dt>{t("projects.detail.documentationBaseline")}</dt>
            <dd>{baselineText(summary.config.documentationBaseline)}</dd>
            <dt>{t("projects.detail.platforms")}</dt>
            <dd>
              {summary.config.platforms && summary.config.platforms.length > 0
                ? summary.config.platforms.join(", ")
                : t("projects.detail.unlimited")}
            </dd>
            <dt>{t("projects.detail.licensePolicy")}</dt>
            <dd>
              <div>
                {t("projects.detail.summaryLicenseAllowed", {
                  value:
                    summary.config.licensePolicy.allowed.length > 0
                      ? summary.config.licensePolicy.allowed.join(", ")
                      : t("projects.detail.summaryNone"),
                })}
              </div>
              <div>
                {t("projects.detail.summaryLicenseDenied", {
                  value:
                    summary.config.licensePolicy.denied.length > 0
                      ? summary.config.licensePolicy.denied.join(", ")
                      : t("projects.detail.summaryNone"),
                })}
              </div>
              <div>
                {summary.config.licensePolicy.allowUnfree
                  ? t("projects.detail.summaryUnfreeAllowed")
                  : t("projects.detail.summaryUnfreeDenied")}
              </div>
            </dd>
          </dl>
          <form
            className="project-config-form"
            onSubmit={(event) => {
              event.preventDefault();
              void savePolicy();
            }}
          >
            <Input
              label={t("projects.detail.allowedPaths")}
              value={configForm.allowedPaths}
              onChange={(event) =>
                setConfigForm((current) => ({
                  ...current,
                  allowedPaths: event.target.value,
                }))
              }
              placeholder={t("projects.detail.allowedPathsPlaceholder")}
              help={t("projects.detail.allowedPathsHelp")}
            />
            <Input
              label={t("projects.detail.excludedPaths")}
              value={configForm.excludedPaths}
              onChange={(event) =>
                setConfigForm((current) => ({
                  ...current,
                  excludedPaths: event.target.value,
                }))
              }
              placeholder={t("projects.detail.excludedPathsPlaceholder")}
              help={t("projects.detail.excludedPathsHelp")}
            />
            <Input
              label={t("projects.detail.capabilities")}
              value={configForm.capabilities}
              onChange={(event) =>
                setConfigForm((current) => ({
                  ...current,
                  capabilities: event.target.value,
                }))
              }
              placeholder={t("projects.detail.capabilitiesPlaceholder")}
              help={t("projects.detail.capabilitiesHelp")}
            />
            <Input
              label={t("projects.detail.documentationBaseline")}
              value={configForm.documentationBaseline}
              onChange={(event) =>
                setConfigForm((current) => ({
                  ...current,
                  documentationBaseline: event.target.value,
                }))
              }
              help={t("projects.detail.documentationBaselineHelp")}
            />
            <Input
              label={t("projects.detail.platforms")}
              value={configForm.platforms}
              onChange={(event) =>
                setConfigForm((current) => ({
                  ...current,
                  platforms: event.target.value,
                }))
              }
              placeholder={t("projects.detail.platformsPlaceholder")}
              help={t("projects.detail.platformsHelp")}
            />
            <fieldset className="project-config-quality">
              <legend>{t("projects.detail.qualityProfile")}</legend>
              <Input
                label={t("projects.detail.qualityKinds")}
                value={configForm.qualityKinds}
                onChange={(event) =>
                  setConfigForm((current) => ({
                    ...current,
                    qualityKinds: event.target.value,
                  }))
                }
                placeholder={t("projects.detail.qualityKindsPlaceholder")}
                help={t("projects.detail.qualityProfileHelp")}
              />
              <Input
                label={t("projects.detail.qualityTags")}
                value={configForm.qualityTags}
                onChange={(event) =>
                  setConfigForm((current) => ({
                    ...current,
                    qualityTags: event.target.value,
                  }))
                }
                placeholder={t("projects.detail.qualityTagsPlaceholder")}
                help={t("projects.detail.qualityProfileHelp")}
              />
            </fieldset>
            <fieldset className="project-config-license">
              <legend>{t("projects.detail.licensePolicy")}</legend>
              <Input
                label={t("projects.detail.licenseAllowed")}
                value={configForm.licenseAllowed}
                onChange={(event) =>
                  setConfigForm((current) => ({
                    ...current,
                    licenseAllowed: event.target.value,
                  }))
                }
                placeholder={t("projects.detail.licenseAllowedPlaceholder")}
                help={t("projects.detail.licenseHelp")}
              />
              <Input
                label={t("projects.detail.licenseDenied")}
                value={configForm.licenseDenied}
                onChange={(event) =>
                  setConfigForm((current) => ({
                    ...current,
                    licenseDenied: event.target.value,
                  }))
                }
                placeholder={t("projects.detail.licenseDeniedPlaceholder")}
                help={t("projects.detail.licenseHelp")}
              />
              <Checkbox
                label={t("projects.detail.licenseAllowUnfree")}
                checked={configForm.allowUnfree}
                onChange={(event) =>
                  setConfigForm((current) => ({
                    ...current,
                    allowUnfree: event.target.checked,
                  }))
                }
              />
            </fieldset>
            <div className="project-config-checks">
              <Checkbox
                label={t("projects.detail.configActive")}
                checked={configForm.active}
                onChange={(event) =>
                  setConfigForm((current) => ({
                    ...current,
                    active: event.target.checked,
                  }))
                }
              />
              <p className="muted">{t("projects.detail.activeHelp")}</p>
            </div>
            <div className="project-config-actions">
              <Button type="submit" variant="secondary" disabled={savingPolicy}>
                {savingPolicy
                  ? t("projects.detail.savingPolicy")
                  : t("projects.detail.savePolicy")}
              </Button>
            </div>
          </form>
        </Panel>
      </div>

      <Panel
        className="project-autonomy-charter"
        data-testid="project-autonomy-charter"
      >
        <h2>{t("projects.detail.charterTitle")}</h2>
        <p className="muted">{t("projects.detail.charterDescription")}</p>
        {charterError && (
          <p className="error" role="alert">
            {charterError}
          </p>
        )}
        {charter ? (
          <>
            <p className="muted">
              {t("projects.detail.charterRevision", {
                revision: charter.revision,
              })}{" "}
              ·{" "}
              {charter.active
                ? t("projects.detail.charterActive")
                : t("projects.detail.charterInactive")}
            </p>
            <dl className="project-facts">
              <dt>{t("projects.detail.charterScope")}</dt>
              <dd>{charter.scopeSummary}</dd>
              <dt>{t("projects.detail.charterExcluded")}</dt>
              <dd>
                {charter.excludedPaths.length > 0
                  ? charter.excludedPaths.join(", ")
                  : "—"}
              </dd>
              <dt>{t("projects.detail.charterBudgets")}</dt>
              <dd>
                <dl className="project-facts">
                  <dt>{t("projects.detail.charterMaxCost")}</dt>
                  <dd>
                    {charter.budgets.maxCostMicros === null
                      ? t("projects.detail.unlimited")
                      : charter.budgets.maxCostMicros}
                  </dd>
                  <dt>{t("projects.detail.charterMaxWallClock")}</dt>
                  <dd>
                    {charter.budgets.maxWallClockSecs === null
                      ? t("projects.detail.unlimited")
                      : charter.budgets.maxWallClockSecs}
                  </dd>
                  <dt>{t("projects.detail.charterMaxRepair")}</dt>
                  <dd>
                    {charter.budgets.maxRepairCycles === null
                      ? t("projects.detail.unlimited")
                      : charter.budgets.maxRepairCycles}
                  </dd>
                  <dt>{t("projects.detail.charterMaxToolInstalls")}</dt>
                  <dd>
                    {charter.budgets.maxToolInstalls === null
                      ? t("projects.detail.unlimited")
                      : charter.budgets.maxToolInstalls}
                  </dd>
                </dl>
              </dd>
              <dt>{t("projects.detail.charterAllowedEffects")}</dt>
              <dd>
                {charter.allowedExternalEffects.length > 0
                  ? charter.allowedExternalEffects.join(", ")
                  : "—"}
              </dd>
              <dt>{t("projects.detail.charterReservedActions")}</dt>
              <dd>
                {charter.reservedActions.length > 0
                  ? charter.reservedActions.join(", ")
                  : "—"}
              </dd>
            </dl>
          </>
        ) : (
          <p className="muted">{t("projects.detail.charterEmpty")}</p>
        )}
        <Button
          variant="secondary"
          disabled={savingCharter}
          onClick={() => void saveCharter()}
        >
          {savingCharter
            ? t("projects.detail.charterSaving")
            : charter
              ? t("projects.detail.charterSave")
              : t("projects.detail.charterCreate")}
        </Button>
      </Panel>

      <DeliveryPolicyEditor projectId={projectId} />

      <Panel className="project-tooling" data-testid="project-tooling">
        <div className="project-tooling-head">
          <div>
            <h2>
              <Wrench size={18} aria-hidden="true" />{" "}
              {t("projects.detail.toolingTitle")}
            </h2>
            <p className="muted">{t("projects.detail.toolingDescription")}</p>
          </div>
        </div>
        {!discovery ? (
          <p className="muted">{t("projects.detail.noDiscovery")}</p>
        ) : (
          <>
            <p className="muted">
              {t("projects.detail.discoveryMeta", {
                commit: shortId(discovery.baseCommit, 12),
                date: formatDate(discovery.scannedAt),
              })}{" "}
              {discovery.baseCommit !== project.base_commit && (
                <Badge tone="attention">
                  {t("projects.detail.discoveryStale")}
                </Badge>
              )}
            </p>
            {discovery.discovery.toolchains.length === 0 ? (
              <p className="muted">{t("projects.detail.noToolchains")}</p>
            ) : (
              <ul className="project-toolchain-list">
                {discovery.discovery.toolchains.map((toolchain) => (
                  <li key={toolchain.id}>
                    <div>
                      <strong>{toolchain.label}</strong>{" "}
                      <code>{toolchain.id}</code>
                    </div>
                    <div className="muted">
                      {toolchain.manifests.join(", ")}
                    </div>
                    <div className="muted">
                      {toolchain.evidence.join(" · ")}
                    </div>
                  </li>
                ))}
              </ul>
            )}
            <p className="muted">
              {t("projects.detail.advisory")}{" "}
              <code>{discovery.discovery.provenance}</code>
            </p>
            {summary.tooling && (
              <>
                <h3>{t("projects.detail.suggestedCapabilities")}</h3>
                <div className="project-capabilities">
                  {summary.tooling.suggested_capabilities.map((capability) => (
                    <Badge key={capability} tone="accent">
                      {capability}
                    </Badge>
                  ))}
                </div>

                <h3>{t("projects.detail.suggestedChecks")}</h3>
                {summary.tooling.suggested_checks.length === 0 ? (
                  <p className="muted">
                    {t("projects.detail.noSuggestedChecks")}
                  </p>
                ) : (
                  <div className="table-responsive">
                    <table>
                      <thead>
                        <tr>
                          <th>{t("projects.detail.checkId")}</th>
                          <th>{t("projects.detail.checkKind")}</th>
                          <th>{t("projects.detail.checkCommand")}</th>
                        </tr>
                      </thead>
                      <tbody>
                        {summary.tooling.suggested_checks.map((check) => (
                          <tr key={check.id}>
                            <td data-label={t("projects.detail.checkId")}>
                              <code>{check.id}</code>
                              <div className="muted">{check.description}</div>
                            </td>
                            <td data-label={t("projects.detail.checkKind")}>
                              {check.kind}
                            </td>
                            <td data-label={t("projects.detail.checkCommand")}>
                              <code>{check.command.join(" ")}</code>
                            </td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  </div>
                )}
              </>
            )}
          </>
        )}
      </Panel>

      <details className="project-technical">
        <summary>{t("projects.detail.technical")}</summary>
        <dl className="project-facts">
          <dt>{t("projects.detail.projectId")}</dt>
          <dd>
            <code>{project.id}</code>
          </dd>
          <dt>{t("projects.detail.repositoryPath")}</dt>
          <dd>
            <code>{project.technical.repository_path}</code>
          </dd>
          <dt>{t("projects.detail.identity")}</dt>
          <dd>
            <code>{project.technical.identity}</code>
          </dd>
          <dt>{t("projects.detail.sourceKey")}</dt>
          <dd>
            <code>{project.technical.source_key}</code>
          </dd>
          <dt>{t("projects.detail.configHash")}</dt>
          <dd>
            <code>{summary.config.configHash}</code>
          </dd>
        </dl>
      </details>
    </div>
  );
}
