import { useCallback, useEffect, useState } from "react";
import { Badge } from "../components/ui/Badge";
import { Button } from "../components/ui/Button";
import { Checkbox, Input, Select, Textarea } from "../components/ui/Field";
import {
  EmptyState,
  ErrorState,
  LoadingState,
  Panel,
} from "../components/ui/Surface";
import {
  CoreApiError,
  coreApi,
  type ExecutionOperationLimits,
  type ExecutionProfile,
  type ExecutionProfileCategory,
  type ExecutionProfileWrite,
  type ExecutionProgressPolicy,
  type ExecutionReviewPolicy,
  type ExecutionRiskClass,
  type Project,
  type ResolvedExecutionProfile,
  type ReviewerMode,
  type ReviewerSpecialization,
} from "../coreApi";
import {
  DEFAULT_OPERATION_LIMITS,
  DEFAULT_PROGRESS_POLICY,
} from "../executionDefaults";
import { formatTimestamp } from "../format";
import { type MessageKey, useI18n } from "../i18n";
import { errorMessage, isStaleConflict } from "../lib/errors";

const CATEGORIES: ExecutionProfileCategory[] = [
  "BUDGET",
  "BALANCED",
  "QUALITY",
  "CUSTOM",
];

const RISK_CLASSES: ExecutionRiskClass[] = ["R0", "R1", "R2", "R3"];

const REVIEW_MODES: ReviewerMode[] = ["COMBINED", "INDEPENDENT"];

const REVIEW_SPECIALIZATIONS: Array<{
  id: ReviewerSpecialization;
  labelKey: MessageKey;
}> = [
  {
    id: "functional",
    labelKey: "execProfiles.reviewPolicy.specialization.functional",
  },
  {
    id: "architecture",
    labelKey: "execProfiles.reviewPolicy.specialization.architecture",
  },
  {
    id: "code_quality",
    labelKey: "execProfiles.reviewPolicy.specialization.code_quality",
  },
  {
    id: "security",
    labelKey: "execProfiles.reviewPolicy.specialization.security",
  },
  {
    id: "testing",
    labelKey: "execProfiles.reviewPolicy.specialization.testing",
  },
  {
    id: "operability",
    labelKey: "execProfiles.reviewPolicy.specialization.operability",
  },
];

const DEFAULT_REVIEW_POLICY: ExecutionReviewPolicy = {
  minimumMode: "COMBINED",
  requiredSpecializations: [],
};

function categoryKey(category: ExecutionProfileCategory): MessageKey {
  return `execProfiles.category.${category}` as MessageKey;
}

const OPERATION_LIMIT_FIELDS: Array<{
  field: keyof ExecutionOperationLimits;
  labelKey: MessageKey;
  helpKey?: MessageKey;
  max: number;
}> = [
  {
    field: "modelRequestTimeoutSecs",
    labelKey: "execProfiles.operations.modelRequestTimeout",
    helpKey: "execProfiles.operations.modelRequestTimeoutHelp",
    max: 3_600,
  },
  {
    field: "toolCallTimeoutSecs",
    labelKey: "execProfiles.operations.toolCallTimeout",
    max: 3_600,
  },
  {
    field: "maxRequestBytes",
    labelKey: "execProfiles.operations.maxRequestBytes",
    max: 64 * 1024 * 1024,
  },
  {
    field: "maxResponseBytes",
    labelKey: "execProfiles.operations.maxResponseBytes",
    max: 64 * 1024 * 1024,
  },
  {
    field: "maxGenerationTokens",
    labelKey: "execProfiles.operations.maxGenerationTokens",
    max: 1_000_000,
  },
  {
    field: "maxInFlightOperations",
    labelKey: "execProfiles.operations.maxInFlight",
    max: 32,
  },
];

interface ProfileDraft {
  id: string | null;
  expectedRevision: number | null;
  name: string;
  description: string;
  category: ExecutionProfileCategory;
  operations: ExecutionOperationLimits;
  progress: ExecutionProgressPolicy;
  autoStartEnabled: boolean;
  autoStartRiskClasses: ExecutionRiskClass[];
  reviewMinimumMode: ReviewerMode;
  reviewSpecializations: ReviewerSpecialization[];
  reviewPolicyReported: boolean;
}

function newDraft(t: ReturnType<typeof useI18n>["t"]): ProfileDraft {
  return {
    id: null,
    expectedRevision: null,
    name: t("execProfiles.new.defaultName"),
    description: t("execProfiles.new.defaultDescription"),
    category: "BALANCED",
    operations: { ...DEFAULT_OPERATION_LIMITS },
    progress: { ...DEFAULT_PROGRESS_POLICY },
    autoStartEnabled: false,
    autoStartRiskClasses: [],
    reviewMinimumMode: DEFAULT_REVIEW_POLICY.minimumMode,
    reviewSpecializations: [...DEFAULT_REVIEW_POLICY.requiredSpecializations],
    reviewPolicyReported: true,
  };
}

function draftFromProfile(profile: ExecutionProfile): ProfileDraft {
  const review = profile.reviewPolicy ?? DEFAULT_REVIEW_POLICY;
  return {
    id: profile.id,
    expectedRevision: profile.revision,
    name: profile.name,
    description: profile.description,
    category: profile.category,
    operations: { ...profile.operations },
    progress: { ...profile.progress },
    autoStartEnabled: profile.autoStart.enabled,
    autoStartRiskClasses: [...profile.autoStart.riskClasses],
    reviewMinimumMode: review.minimumMode,
    reviewSpecializations: [...review.requiredSpecializations],
    reviewPolicyReported:
      profile.reviewPolicy !== undefined && profile.reviewPolicy !== null,
  };
}

function draftToWrite(draft: ProfileDraft): ExecutionProfileWrite {
  return {
    name: draft.name.trim(),
    description: draft.description.trim(),
    category: draft.category,
    operations: { ...draft.operations },
    progress: { ...draft.progress },
    auto_start: {
      enabled: draft.autoStartEnabled,
      risk_classes: [...draft.autoStartRiskClasses].sort(),
    },
    review_policy: {
      minimumMode: draft.reviewMinimumMode,
      requiredSpecializations: REVIEW_SPECIALIZATIONS.map(
        (specialization) => specialization.id,
      ).filter((id) => draft.reviewSpecializations.includes(id)),
    },
  };
}

function validateDraft(
  draft: ProfileDraft,
  t: ReturnType<typeof useI18n>["t"],
): string | null {
  const name = draft.name.trim();
  if (name.length === 0) return t("execProfiles.validation.nameRequired");
  if (name.length > 80) return t("execProfiles.validation.nameTooLong");
  if (draft.description.trim().length > 500) {
    return t("execProfiles.validation.descriptionTooLong");
  }
  if (draft.autoStartEnabled && draft.autoStartRiskClasses.length === 0) {
    return t("execProfiles.validation.riskRequired");
  }
  for (const operation of OPERATION_LIMIT_FIELDS) {
    const value = draft.operations[operation.field];
    if (!Number.isFinite(value) || value < 1 || value > operation.max) {
      return t("execProfiles.validation.operationRange", {
        field: t(operation.labelKey),
        min: 1,
        max: operation.max,
      });
    }
  }
  const progressChecks: Array<[MessageKey, number, number, number]> = [
    [
      "execProfiles.progress.identicalFailure",
      draft.progress.identicalFailureThreshold,
      1,
      1_000_000,
    ],
    [
      "execProfiles.progress.noDelta",
      draft.progress.noDeltaThreshold,
      1,
      1_000_000,
    ],
  ];
  for (const [label, value, min, max] of progressChecks) {
    if (!Number.isFinite(value) || value < min || value > max) {
      return t("execProfiles.validation.progressRange", {
        field: t(label),
        min,
        max,
      });
    }
  }
  const autonomy = draft.progress.autonomy;
  if (autonomy?.enabled) {
    const points = autonomy.repairPointBudgets;
    const cycles = autonomy.repairCycleBudgets;
    if (
      !Number.isFinite(points[0]) ||
      points[0] < 1 ||
      !Number.isFinite(cycles[0]) ||
      cycles[0] < 1 ||
      points[2] !== 0 ||
      cycles[2] !== 0 ||
      points[3] !== 0 ||
      cycles[3] !== 0
    ) {
      return t("execProfiles.validation.autonomyBudget");
    }
  }
  return null;
}

function reviewPolicySummary(
  profile: ExecutionProfile,
  t: ReturnType<typeof useI18n>["t"],
  formatNumber: ReturnType<typeof useI18n>["formatNumber"],
): string {
  if (!profile.reviewPolicy) {
    return t("execProfiles.reviewPolicy.unavailable");
  }
  const mode =
    profile.reviewPolicy.minimumMode === "INDEPENDENT"
      ? t("execProfiles.reviewPolicy.mode.INDEPENDENT")
      : t("execProfiles.reviewPolicy.mode.COMBINED");
  const specializations = profile.reviewPolicy.requiredSpecializations;
  const names =
    specializations.length === 0
      ? t("execProfiles.reviewPolicy.none")
      : specializations.join(", ");
  return t("execProfiles.reviewPolicy.summary", {
    mode,
    count: formatNumber(specializations.length),
    specializations: names,
  });
}

export function ExecutionProfiles() {
  const { t, formatNumber, locale } = useI18n();
  const [profiles, setProfiles] = useState<ExecutionProfile[]>([]);
  const [projects, setProjects] = useState<Project[]>([]);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [draft, setDraft] = useState<ProfileDraft | null>(null);
  const [loaded, setLoaded] = useState(false);
  const [lastLoadedAt, setLastLoadedAt] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [formError, setFormError] = useState<string | null>(null);
  const [stale, setStale] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [projectDefaultTarget, setProjectDefaultTarget] = useState("");
  const [resolution, setResolution] = useState<ResolvedExecutionProfile | null>(
    null,
  );
  const [resolutionError, setResolutionError] = useState<string | null>(null);

  const load = useCallback(async () => {
    try {
      const [list, projectList] = await Promise.all([
        coreApi.listExecutionProfiles(),
        coreApi.listProjects(),
      ]);
      setProfiles(list.profiles);
      setProjects(projectList);
      setLastLoadedAt(new Date().toISOString());
      setLoaded(true);
      setError(null);
    } catch (cause) {
      setError(errorMessage(cause, t("execProfiles.error.load")));
    }
  }, [t]);

  useEffect(() => {
    void load();
  }, [load]);

  useEffect(() => {
    if (
      projectDefaultTarget === "" ||
      !projects.some((project) => project.id === projectDefaultTarget)
    ) {
      const first = projects[0];
      if (first) setProjectDefaultTarget(first.id);
    }
  }, [projectDefaultTarget, projects]);

  const refreshResolution = useCallback(async () => {
    if (projectDefaultTarget === "") {
      setResolution(null);
      setResolutionError(null);
      return;
    }
    try {
      const value =
        await coreApi.getProjectExecutionProfile(projectDefaultTarget);
      setResolution(value);
      setResolutionError(null);
    } catch (cause) {
      if (cause instanceof CoreApiError && cause.status === 404) {
        setResolution(null);
        setResolutionError(null);
        return;
      }
      setResolution(null);
      setResolutionError(
        errorMessage(cause, t("execProfiles.error.resolution")),
      );
    }
  }, [projectDefaultTarget, t]);

  useEffect(() => {
    void refreshResolution();
  }, [refreshResolution]);

  function updateProgress(patch: Partial<ExecutionProgressPolicy>) {
    setDraft((current) =>
      current
        ? { ...current, progress: { ...current.progress, ...patch } }
        : current,
    );
  }

  function updateOperation(
    field: keyof ExecutionOperationLimits,
    value: number,
  ) {
    setDraft((current) =>
      current
        ? { ...current, operations: { ...current.operations, [field]: value } }
        : current,
    );
  }

  function selectProfile(profile: ExecutionProfile) {
    setSelectedId(profile.id);
    setDraft(draftFromProfile(profile));
    setFormError(null);
    setStale(false);
    setNotice(null);
  }

  function startNewProfile() {
    setSelectedId(null);
    setDraft(newDraft(t));
    setFormError(null);
    setStale(false);
    setNotice(null);
  }

  async function reloadCurrentRevision() {
    if (!draft?.id) return;
    setBusy(true);
    setError(null);
    try {
      const fresh = await coreApi.getExecutionProfile(draft.id);
      setDraft(draftFromProfile(fresh));
      setStale(false);
      setNotice(
        t("execProfiles.notice.reloaded", { revision: fresh.revision }),
      );
      await load();
    } catch (cause) {
      setError(errorMessage(cause, t("execProfiles.error.reload")));
    } finally {
      setBusy(false);
    }
  }

  async function saveProfile(event: React.FormEvent) {
    event.preventDefault();
    if (!draft) return;
    setFormError(null);
    setNotice(null);
    setError(null);
    const validation = validateDraft(draft, t);
    if (validation) {
      setFormError(validation);
      return;
    }
    setBusy(true);
    try {
      const payload = draftToWrite(draft);
      const saved =
        draft.id === null
          ? await coreApi.createExecutionProfile(payload)
          : await coreApi.updateExecutionProfile(draft.id, {
              ...payload,
              expected_revision: draft.expectedRevision ?? 0,
            });
      setSelectedId(saved.id);
      setDraft(draftFromProfile(saved));
      setStale(false);
      setNotice(
        t("execProfiles.notice.saved", {
          name: saved.name,
          revision: saved.revision,
          state:
            saved.executable === false
              ? t("execProfiles.state.draftNotExecutable")
              : saved.executable === true
                ? t("execProfiles.state.executable")
                : t("execProfiles.state.notReported"),
        }),
      );
      await load();
    } catch (cause) {
      if (isStaleConflict(cause, "EXECUTION_PROFILE_STALE")) {
        setStale(true);
        setFormError(null);
      } else {
        setFormError(errorMessage(cause, t("execProfiles.error.save")));
      }
    } finally {
      setBusy(false);
    }
  }

  async function setDefault(
    profile: ExecutionProfile,
    scope: "global" | "project",
  ) {
    setBusy(true);
    setError(null);
    setNotice(null);
    try {
      await coreApi.setExecutionProfileDefault(
        profile.id,
        scope === "global"
          ? { scope: "global" }
          : { scope: "project", project_id: projectDefaultTarget },
      );
      setNotice(
        scope === "global"
          ? t("execProfiles.notice.globalDefaultSet", { name: profile.name })
          : t("execProfiles.notice.projectDefaultSet", { name: profile.name }),
      );
      await load();
      await refreshResolution();
    } catch (cause) {
      setError(errorMessage(cause, t("execProfiles.error.defaultSet")));
    } finally {
      setBusy(false);
    }
  }

  async function clearDefault(
    profile: ExecutionProfile,
    scope: "global" | "project",
  ) {
    setBusy(true);
    setError(null);
    setNotice(null);
    try {
      await coreApi.clearExecutionProfileDefault(
        profile.id,
        scope === "global"
          ? { scope: "global" }
          : { scope: "project", project_id: projectDefaultTarget },
      );
      setNotice(
        scope === "global"
          ? t("execProfiles.notice.globalDefaultCleared")
          : t("execProfiles.notice.projectDefaultCleared"),
      );
      await load();
      await refreshResolution();
    } catch (cause) {
      setError(errorMessage(cause, t("execProfiles.error.defaultCleared")));
    } finally {
      setBusy(false);
    }
  }

  if (!loaded) {
    if (error) {
      return (
        <ErrorState
          title={t("execProfiles.unavailableTitle")}
          message={error}
          action={
            <Button onClick={() => void load()}>{t("common.retry")}</Button>
          }
        />
      );
    }
    return <LoadingState label={t("execProfiles.loading")} />;
  }

  const selectedProfile =
    selectedId === null
      ? null
      : (profiles.find((profile) => profile.id === selectedId) ?? null);
  const defaultProject = projects.find(
    (project) => project.id === projectDefaultTarget,
  );

  return (
    <div className="execution-profiles">
      <Panel className="execution-profiles-list">
        <div className="section-heading">
          <div>
            <h2>{t("execProfiles.title", { count: profiles.length })}</h2>
            <p className="muted">{t("execProfiles.description")}</p>
          </div>
          <div className="row">
            <Button
              variant="primary"
              size="sm"
              disabled={busy}
              onClick={startNewProfile}
            >
              {t("execProfiles.newProfile")}
            </Button>
            <Button size="sm" disabled={busy} onClick={() => void load()}>
              {t("execProfiles.refresh")}
            </Button>
          </div>
        </div>

        <p className="muted">
          <span className="ui-visually-hidden">
            {t("execProfiles.metaAria", {
              date: lastLoadedAt ? formatTimestamp(lastLoadedAt, locale) : "—",
              projects: projects.length,
            })}
          </span>
          {t("execProfiles.meta", {
            date: lastLoadedAt ? formatTimestamp(lastLoadedAt, locale) : "—",
            projects: projects.length,
          })}
        </p>
        <p className="muted">{t("execProfiles.routeSourceNote")}</p>

        {error && (
          <div className="ui-callout ui-callout--danger" role="alert">
            <p>{t("execProfiles.error.stale", { error })}</p>
            <Button size="sm" onClick={() => void load()}>
              {t("common.retry")}
            </Button>
          </div>
        )}
        {notice && <p className="notice">{notice}</p>}

        {profiles.length === 0 ? (
          <EmptyState
            title={t("execProfiles.emptyTitle")}
            description={t("execProfiles.emptyDescription")}
            action={
              <Button
                variant="primary"
                disabled={busy}
                onClick={startNewProfile}
              >
                {t("execProfiles.emptyAction")}
              </Button>
            }
          />
        ) : (
          <div className="execution-profiles-table">
            <table aria-label={t("execProfiles.table.aria")}>
              <thead>
                <tr>
                  <th scope="col">{t("execProfiles.table.profile")}</th>
                  <th scope="col">{t("execProfiles.table.category")}</th>
                  <th scope="col">{t("execProfiles.table.reviewPolicy")}</th>
                  <th scope="col">{t("execProfiles.table.revision")}</th>
                  <th scope="col">{t("execProfiles.table.hash")}</th>
                  <th scope="col">{t("execProfiles.table.executable")}</th>
                  <th scope="col">{t("execProfiles.table.defaults")}</th>
                  <th scope="col">{t("execProfiles.table.action")}</th>
                </tr>
              </thead>
              <tbody>
                {profiles.map((profile) => (
                  <tr key={profile.id}>
                    <th scope="row">
                      <strong>{profile.name}</strong>
                      {profile.description !== "" && (
                        <span className="execution-profile-role-note">
                          {profile.description}
                        </span>
                      )}
                    </th>
                    <td data-label={t("execProfiles.table.category")}>
                      <Badge tone="neutral">
                        {t(categoryKey(profile.category))}
                      </Badge>
                    </td>
                    <td data-label={t("execProfiles.table.reviewPolicy")}>
                      {reviewPolicySummary(profile, t, formatNumber)}
                    </td>
                    <td data-label={t("execProfiles.table.revision")}>
                      {profile.revision}
                      <span className="execution-profile-role-note">
                        <code>{profile.revisionId}</code>
                      </span>
                    </td>
                    <td data-label={t("execProfiles.table.hash")}>
                      <code className="execution-profile-hash">
                        {profile.contentHash}
                      </code>
                    </td>
                    <td data-label={t("execProfiles.table.executable")}>
                      {profile.executable === undefined ? (
                        <Badge tone="neutral">
                          {t("execProfiles.state.notReported")}
                        </Badge>
                      ) : (
                        <Badge
                          tone={profile.executable ? "success" : "attention"}
                        >
                          {profile.executable
                            ? t("execProfiles.badge.executable")
                            : t("execProfiles.badge.draft")}
                        </Badge>
                      )}
                      {(profile.warnings?.length ?? 0) > 0 && (
                        <span className="execution-profile-role-note">
                          {t("execProfiles.table.warnings", {
                            count: profile.warnings?.length ?? 0,
                          })}
                        </span>
                      )}
                    </td>
                    <td data-label={t("execProfiles.table.defaults")}>
                      {profile.globalDefault && (
                        <Badge tone="info">
                          {t("execProfiles.table.globalDefault")}
                        </Badge>
                      )}
                      {profile.projectDefaults.map((projectId) => (
                        <Badge key={projectId} tone="neutral">
                          {t("execProfiles.table.projectDefault", {
                            id:
                              projects.find(
                                (project) => project.id === projectId,
                              )?.repository ?? projectId.slice(0, 8),
                          })}
                        </Badge>
                      ))}
                      {!profile.globalDefault &&
                        profile.projectDefaults.length === 0 && (
                          <span className="muted">
                            {t("execProfiles.table.none")}
                          </span>
                        )}
                    </td>
                    <td className="execution-profile-row-action">
                      <Button size="sm" onClick={() => selectProfile(profile)}>
                        {t("execProfiles.table.edit")}
                      </Button>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}

        {selectedProfile && (
          <section
            className="execution-profile-defaults"
            aria-label={t("execProfiles.defaults.aria")}
          >
            <h3>{t("execProfiles.defaults.title")}</h3>
            <div className="execution-profile-meta">
              {selectedProfile.executable !== undefined && (
                <Badge
                  tone={selectedProfile.executable ? "success" : "attention"}
                >
                  {selectedProfile.executable
                    ? t("execProfiles.badge.executable")
                    : t("execProfiles.badge.draft")}
                </Badge>
              )}
              <span>
                {t("execProfiles.defaults.revision")}{" "}
                <strong>{selectedProfile.revision}</strong>
              </span>
              <span>
                {t("execProfiles.defaults.revisionId")}{" "}
                <code>{selectedProfile.revisionId}</code>
              </span>
              <span>
                {t("execProfiles.defaults.contentHash")}{" "}
                <code className="execution-profile-hash">
                  {selectedProfile.contentHash}
                </code>
              </span>
            </div>
            <p className="muted">
              {reviewPolicySummary(selectedProfile, t, formatNumber)}
            </p>
            {(selectedProfile.warnings?.length ?? 0) > 0 && (
              <div className="ui-callout ui-callout--attention" role="status">
                <p>{t("execProfiles.defaults.warning")}</p>
                <ul>
                  {selectedProfile.warnings?.map((warning) => (
                    <li key={warning}>{warning}</li>
                  ))}
                </ul>
              </div>
            )}
            <div className="execution-profile-default-actions">
              <div className="row">
                {selectedProfile.globalDefault ? (
                  <Button
                    disabled={busy}
                    onClick={() => {
                      if (selectedProfile)
                        void clearDefault(selectedProfile, "global");
                    }}
                  >
                    {t("execProfiles.defaults.clearGlobal")}
                  </Button>
                ) : (
                  <Button
                    disabled={busy || selectedProfile.executable === false}
                    onClick={() => {
                      if (selectedProfile)
                        void setDefault(selectedProfile, "global");
                    }}
                  >
                    {t("execProfiles.defaults.setGlobal")}
                  </Button>
                )}
              </div>
              <div className="execution-profile-project-default">
                <Select
                  label={t("execProfiles.defaults.project")}
                  value={projectDefaultTarget}
                  onChange={(event) =>
                    setProjectDefaultTarget(event.target.value)
                  }
                  disabled={projects.length === 0}
                  help={t("execProfiles.defaults.projectHelp")}
                >
                  {projects.length === 0 && (
                    <option value="">
                      {t("execProfiles.defaults.noProjects")}
                    </option>
                  )}
                  {projects.map((project) => (
                    <option key={project.id} value={project.id}>
                      {project.repository} ({project.id.slice(0, 8)})
                    </option>
                  ))}
                </Select>
                {projectDefaultTarget !== "" &&
                  (selectedProfile.projectDefaults.includes(
                    projectDefaultTarget,
                  ) ? (
                    <Button
                      disabled={busy}
                      onClick={() => {
                        if (selectedProfile)
                          void clearDefault(selectedProfile, "project");
                      }}
                    >
                      {t("execProfiles.defaults.clearProject")}
                    </Button>
                  ) : (
                    <Button
                      disabled={busy || selectedProfile.executable === false}
                      onClick={() => {
                        if (selectedProfile)
                          void setDefault(selectedProfile, "project");
                      }}
                    >
                      {t("execProfiles.defaults.setProject")}
                    </Button>
                  ))}
              </div>
            </div>
            <div className="execution-profile-resolution" role="status">
              {projectDefaultTarget === "" ? (
                <p className="muted">
                  {t("execProfiles.defaults.registerProject")}
                </p>
              ) : resolutionError ? (
                <p className="error">
                  {t("execProfiles.defaults.resolutionError", {
                    error: resolutionError,
                  })}
                </p>
              ) : resolution ? (
                <p>
                  {t("execProfiles.defaults.effective", {
                    project: defaultProject?.repository ?? projectDefaultTarget,
                  })}{" "}
                  <code>{resolution.profileId}</code>{" "}
                  {t("execProfiles.defaults.effectiveRevision", {
                    revision: resolution.revision,
                  })}{" "}
                  <Badge tone="info">{resolution.source}</Badge>
                </p>
              ) : (
                <p className="muted">{t("execProfiles.defaults.noDefault")}</p>
              )}
            </div>
          </section>
        )}
      </Panel>

      {draft && (
        <Panel className="execution-profile-editor">
          <form
            className="settings-form"
            onSubmit={(event) => void saveProfile(event)}
          >
            <div className="section-heading">
              <div>
                <h2>
                  {draft.id
                    ? t("execProfiles.editor.editTitle", {
                        name: draft.name,
                      })
                    : t("execProfiles.editor.newTitle")}
                </h2>
                <p className="muted">{t("execProfiles.editor.description")}</p>
              </div>
              {draft.id && (
                <span className="muted">
                  {t("execProfiles.editor.editingRevision", {
                    revision: draft.expectedRevision ?? 0,
                  })}
                </span>
              )}
            </div>

            {stale && (
              <div className="ui-callout ui-callout--danger" role="alert">
                <p>{t("execProfiles.editor.stale")}</p>
                <Button
                  size="sm"
                  disabled={busy}
                  onClick={() => void reloadCurrentRevision()}
                >
                  {t("execProfiles.editor.reload")}
                </Button>
              </div>
            )}
            {formError && (
              <p className="error" role="alert">
                {formError}
              </p>
            )}

            <div className="grid-2">
              <Input
                label={t("execProfiles.editor.name")}
                value={draft.name}
                maxLength={80}
                onChange={(event) =>
                  setDraft((current) =>
                    current
                      ? { ...current, name: event.target.value }
                      : current,
                  )
                }
              />
              <Select
                label={t("execProfiles.editor.category")}
                value={draft.category}
                onChange={(event) =>
                  setDraft((current) =>
                    current
                      ? {
                          ...current,
                          category: event.target
                            .value as ExecutionProfileCategory,
                        }
                      : current,
                  )
                }
              >
                {CATEGORIES.map((category) => (
                  <option key={category} value={category}>
                    {t(categoryKey(category))}
                  </option>
                ))}
              </Select>
            </div>
            <Textarea
              label={t("execProfiles.editor.profileDescription")}
              value={draft.description}
              maxLength={500}
              rows={2}
              onChange={(event) =>
                setDraft((current) =>
                  current
                    ? { ...current, description: event.target.value }
                    : current,
                )
              }
            />
            <p className="muted">{t("execProfiles.editor.routesMoved")}</p>

            <section
              className="execution-profile-review-policy"
              aria-label={t("execProfiles.reviewPolicy.title")}
            >
              <h3>{t("execProfiles.reviewPolicy.title")}</h3>
              <p className="muted">{t("execProfiles.reviewPolicy.hint")}</p>
              {!draft.reviewPolicyReported && (
                <p className="ui-callout ui-callout--attention" role="status">
                  {t("execProfiles.reviewPolicy.missing")}
                </p>
              )}
              <Select
                label={t("execProfiles.reviewPolicy.minimumMode")}
                value={draft.reviewMinimumMode}
                help={t("execProfiles.reviewPolicy.modeHelp")}
                onChange={(event) =>
                  setDraft((current) =>
                    current
                      ? {
                          ...current,
                          reviewMinimumMode: event.target.value as ReviewerMode,
                        }
                      : current,
                  )
                }
              >
                {REVIEW_MODES.map((mode) => (
                  <option key={mode} value={mode}>
                    {t(`execProfiles.reviewPolicy.mode.${mode}` as MessageKey)}
                  </option>
                ))}
              </Select>
              <fieldset className="agent-role-fields">
                <legend>
                  {t("execProfiles.reviewPolicy.specializations")}
                </legend>
                <div className="settings-checks">
                  {REVIEW_SPECIALIZATIONS.map((specialization) => (
                    <Checkbox
                      key={specialization.id}
                      label={t(specialization.labelKey)}
                      checked={draft.reviewSpecializations.includes(
                        specialization.id,
                      )}
                      onChange={(event) =>
                        setDraft((current) => {
                          if (!current) return current;
                          const selected = new Set(
                            current.reviewSpecializations,
                          );
                          if (event.target.checked) {
                            selected.add(specialization.id);
                          } else {
                            selected.delete(specialization.id);
                          }
                          return {
                            ...current,
                            reviewSpecializations: REVIEW_SPECIALIZATIONS.map(
                              (entry) => entry.id,
                            ).filter((id) => selected.has(id)),
                          };
                        })
                      }
                    />
                  ))}
                </div>
              </fieldset>
            </section>

            <details className="settings-advanced execution-profile-advanced">
              <summary>{t("execProfiles.advanced.title")}</summary>
              <p className="muted">{t("execProfiles.advanced.hint")}</p>
              <h4>{t("execProfiles.operations.title")}</h4>
              <div className="grid-2">
                {OPERATION_LIMIT_FIELDS.map((operation) => (
                  <Input
                    key={operation.field}
                    label={t(operation.labelKey)}
                    type="number"
                    min={1}
                    max={operation.max}
                    value={draft.operations[operation.field]}
                    help={operation.helpKey ? t(operation.helpKey) : undefined}
                    onChange={(event) =>
                      updateOperation(
                        operation.field,
                        Number(event.target.value),
                      )
                    }
                  />
                ))}
              </div>
              <h4>{t("execProfiles.progress.title")}</h4>
              <p className="muted">{t("execProfiles.progress.hint")}</p>
              <Checkbox
                label={t("execProfiles.progress.enabled")}
                checked={draft.progress.enabled}
                onChange={(event) =>
                  updateProgress({ enabled: event.target.checked })
                }
              />
              <div className="grid-2">
                <Input
                  label={t("execProfiles.progress.identicalFailure")}
                  type="number"
                  min={1}
                  max={1000000}
                  value={draft.progress.identicalFailureThreshold}
                  onChange={(event) =>
                    updateProgress({
                      identicalFailureThreshold: Number(event.target.value),
                    })
                  }
                />
                <Input
                  label={t("execProfiles.progress.noDelta")}
                  type="number"
                  min={1}
                  max={1000000}
                  value={draft.progress.noDeltaThreshold}
                  onChange={(event) =>
                    updateProgress({
                      noDeltaThreshold: Number(event.target.value),
                    })
                  }
                />
                <Select
                  label={t("execProfiles.progress.action")}
                  value={draft.progress.action}
                  onChange={(event) =>
                    updateProgress({
                      action: event.target
                        .value as ExecutionProgressPolicy["action"],
                    })
                  }
                >
                  <option value="DIAGNOSE">
                    {t("execProfiles.progress.actionDiagnose")}
                  </option>
                  <option value="ESCALATE">
                    {t("execProfiles.progress.actionEscalate")}
                  </option>
                  <option value="PAUSE">
                    {t("execProfiles.progress.actionPause")}
                  </option>
                </Select>
              </div>
              <Checkbox
                label={t("execProfiles.progress.autonomyEnabled")}
                checked={draft.progress.autonomy?.enabled ?? false}
                onChange={(event) =>
                  updateProgress({
                    autonomy: event.target.checked
                      ? {
                          enabled: true,
                          repairPointBudgets: [8, 5, 0, 0],
                          repairCycleBudgets: [2, 1, 0, 0],
                        }
                      : {
                          enabled: false,
                          repairPointBudgets: [0, 0, 0, 0],
                          repairCycleBudgets: [0, 0, 0, 0],
                        },
                  })
                }
              />
              <p className="muted">{t("execProfiles.progress.autonomyHint")}</p>
              {draft.progress.autonomy?.enabled && (
                <div className="grid-2">
                  {(
                    [
                      ["r0Points", "repairPointBudgets", 0, 65535],
                      ["r0Cycles", "repairCycleBudgets", 1, 1000000],
                      ["r1Points", "repairPointBudgets", 0, 65535],
                      ["r1Cycles", "repairCycleBudgets", 0, 1000000],
                    ] as const
                  ).map(([key, field, min, max]) => {
                    const index =
                      key === "r0Points" || key === "r0Cycles" ? 0 : 1;
                    const autonomy = draft.progress.autonomy;
                    if (!autonomy) return null;
                    return (
                      <Input
                        key={key}
                        label={t(`execProfiles.progress.${key}` as MessageKey)}
                        type="number"
                        min={min}
                        max={max}
                        value={autonomy[field][index]}
                        onChange={(event) => {
                          const values = [...autonomy[field]] as [
                            number,
                            number,
                            number,
                            number,
                          ];
                          values[index] = Number(event.target.value);
                          updateProgress({
                            autonomy: { ...autonomy, [field]: values },
                          });
                        }}
                      />
                    );
                  })}
                </div>
              )}
              <h4>{t("execProfiles.autoStart.title")}</h4>
              <p className="muted">{t("execProfiles.autoStart.hint")}</p>
              <Checkbox
                label={t("execProfiles.autoStart.label")}
                checked={draft.autoStartEnabled}
                onChange={(event) =>
                  setDraft((current) =>
                    current
                      ? {
                          ...current,
                          autoStartEnabled: event.target.checked,
                          autoStartRiskClasses: event.target.checked
                            ? current.autoStartRiskClasses
                            : [],
                        }
                      : current,
                  )
                }
              />
              <div className="settings-checks">
                {RISK_CLASSES.map((risk) => (
                  <Checkbox
                    key={risk}
                    label={risk}
                    checked={draft.autoStartRiskClasses.includes(risk)}
                    disabled={!draft.autoStartEnabled}
                    onChange={(event) =>
                      setDraft((current) => {
                        if (!current) return current;
                        const selected = new Set(current.autoStartRiskClasses);
                        if (event.target.checked) selected.add(risk);
                        else selected.delete(risk);
                        return {
                          ...current,
                          autoStartRiskClasses: RISK_CLASSES.filter((value) =>
                            selected.has(value),
                          ),
                        };
                      })
                    }
                  />
                ))}
              </div>
            </details>

            <div className="row">
              <Button type="submit" variant="primary" disabled={busy}>
                {busy
                  ? t("execProfiles.editor.saving")
                  : draft.id
                    ? t("execProfiles.editor.saveRevision")
                    : t("execProfiles.editor.create")}
              </Button>
              <Button
                type="button"
                disabled={busy}
                onClick={() => {
                  setDraft(null);
                  setSelectedId(null);
                  setStale(false);
                  setFormError(null);
                }}
              >
                {draft.id
                  ? t("execProfiles.editor.close")
                  : t("execProfiles.editor.cancel")}
              </Button>
            </div>
          </form>
        </Panel>
      )}
    </div>
  );
}
