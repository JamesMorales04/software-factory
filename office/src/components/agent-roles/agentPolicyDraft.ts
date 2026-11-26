import type {
  AgentFallbackMode,
  AgentRuntimePolicy,
  AgentSupervisorPolicy,
  AgentSupervisorPolicyView,
  SupervisorInterventionMode,
} from "../../coreApi";
import type { Translate } from "../../i18n";
import { parseIntegerField } from "./agentRoleDraft";

export const RUNTIME_POLICY_LIMITS = {
  maxImplementerConcurrency: 32,
  maxReviewerConcurrency: 32,
  defaultTimeoutSeconds: 3_600,
  defaultMaxRetries: 10,
  handoffTtlSeconds: 86_400,
  noProgressThresholdPercent: 100,
} as const;

export const SUPERVISOR_POLICY_LIMITS = {
  triggerThreshold: 100,
  maxInterventionsPerCampaign: 100,
  cooldownSeconds: 86_400,
} as const;

export interface RuntimePolicyDraft {
  maxImplementerConcurrency: string;
  maxReviewerConcurrency: string;
  defaultTimeoutSeconds: string;
  defaultMaxRetries: string;
  handoffTtlSeconds: string;
  noProgressThresholdPercent: string;
  fallbackMode: AgentFallbackMode;
}

type RuntimePolicyField = keyof RuntimePolicyDraft;
export type RuntimePolicyErrors = Partial<Record<RuntimePolicyField, string>>;

export function runtimeDraftFromPolicy(
  policy: AgentRuntimePolicy,
): RuntimePolicyDraft {
  return {
    maxImplementerConcurrency: String(policy.maxImplementerConcurrency),
    maxReviewerConcurrency: String(policy.maxReviewerConcurrency),
    defaultTimeoutSeconds: String(policy.defaultTimeoutSeconds),
    defaultMaxRetries: String(policy.defaultMaxRetries),
    handoffTtlSeconds: String(policy.handoffTtlSeconds),
    noProgressThresholdPercent: String(policy.noProgressThresholdPercent),
    fallbackMode: policy.fallbackMode,
  };
}

export function runtimeDraftToPolicy(
  draft: RuntimePolicyDraft,
): AgentRuntimePolicy {
  return {
    maxImplementerConcurrency: Number(draft.maxImplementerConcurrency),
    maxReviewerConcurrency: Number(draft.maxReviewerConcurrency),
    defaultTimeoutSeconds: Number(draft.defaultTimeoutSeconds),
    defaultMaxRetries: Number(draft.defaultMaxRetries),
    handoffTtlSeconds: Number(draft.handoffTtlSeconds),
    noProgressThresholdPercent: Number(draft.noProgressThresholdPercent),
    fallbackMode: draft.fallbackMode,
  };
}

export function validateRuntimeDraft(
  draft: RuntimePolicyDraft,
  t: Translate,
): RuntimePolicyErrors {
  const errors: RuntimePolicyErrors = {};
  const checks: Array<{
    field: Exclude<RuntimePolicyField, "fallbackMode">;
    label: string;
    min: number;
    max: number;
  }> = [
    {
      field: "maxImplementerConcurrency",
      label: t("agentRoles.runtime.maxImplementerConcurrency"),
      min: 1,
      max: RUNTIME_POLICY_LIMITS.maxImplementerConcurrency,
    },
    {
      field: "maxReviewerConcurrency",
      label: t("agentRoles.runtime.maxReviewerConcurrency"),
      min: 1,
      max: RUNTIME_POLICY_LIMITS.maxReviewerConcurrency,
    },
    {
      field: "defaultTimeoutSeconds",
      label: t("agentRoles.runtime.defaultTimeoutSeconds"),
      min: 1,
      max: RUNTIME_POLICY_LIMITS.defaultTimeoutSeconds,
    },
    {
      field: "defaultMaxRetries",
      label: t("agentRoles.runtime.defaultMaxRetries"),
      min: 0,
      max: RUNTIME_POLICY_LIMITS.defaultMaxRetries,
    },
    {
      field: "handoffTtlSeconds",
      label: t("agentRoles.runtime.handoffTtlSeconds"),
      min: 1,
      max: RUNTIME_POLICY_LIMITS.handoffTtlSeconds,
    },
    {
      field: "noProgressThresholdPercent",
      label: t("agentRoles.runtime.noProgressThresholdPercent"),
      min: 1,
      max: RUNTIME_POLICY_LIMITS.noProgressThresholdPercent,
    },
  ];
  for (const check of checks) {
    if (parseIntegerField(draft[check.field], check.min, check.max) === null) {
      errors[check.field] = t("agentRoles.validation.range", {
        field: check.label,
        min: check.min,
        max: check.max,
      });
    }
  }
  return errors;
}

export interface SupervisorPolicyDraft {
  enabled: boolean;
  stageTransition: boolean;
  failedAttemptsEnabled: boolean;
  failedAttemptsThreshold: string;
  repairEnabled: boolean;
  repairThreshold: string;
  noProgressEnabled: boolean;
  noProgressPercent: string;
  noProgressDiagnoseAfterCheckpoints: string;
  reviewerBlocked: boolean;
  riskChange: boolean;
  budgetWarningPercent: string;
  specAmbiguity: boolean;
  providerFailureEnabled: boolean;
  providerFailureThreshold: string;
  ownerMessage: boolean;
  maxInterventionsPerCampaign: string;
  interventionMode: SupervisorInterventionMode;
  cooldownSeconds: string;
  escalateToOwner: boolean;
}

type SupervisorPolicyField =
  | "enabled"
  | "route"
  | "triggers"
  | "failedAttemptsThreshold"
  | "repairThreshold"
  | "noProgressPercent"
  | "noProgressDiagnoseAfterCheckpoints"
  | "budgetWarningPercent"
  | "providerFailureThreshold"
  | "maxInterventionsPerCampaign"
  | "interventionMode"
  | "cooldownSeconds"
  | "escalateToOwner";

export type SupervisorPolicyErrors = Partial<
  Record<SupervisorPolicyField, string>
>;

function thresholdText(value: number | null): string {
  return value === null ? "" : String(value);
}

export function supervisorDraftFromPolicy(
  policy: AgentSupervisorPolicy,
): SupervisorPolicyDraft {
  return {
    enabled: policy.enabled,
    stageTransition: policy.triggers.stageTransition,
    failedAttemptsEnabled: policy.triggers.failedAttemptsThreshold !== null,
    failedAttemptsThreshold: thresholdText(
      policy.triggers.failedAttemptsThreshold,
    ),
    repairEnabled: policy.triggers.repairThreshold !== null,
    repairThreshold: thresholdText(policy.triggers.repairThreshold),
    noProgressEnabled: policy.triggers.noProgressPercent !== null,
    noProgressPercent: thresholdText(policy.triggers.noProgressPercent),
    noProgressDiagnoseAfterCheckpoints: String(
      policy.triggers.noProgressDiagnoseAfterCheckpoints,
    ),
    reviewerBlocked: policy.triggers.reviewerBlocked,
    riskChange: policy.triggers.riskChange,
    budgetWarningPercent: String(policy.triggers.budgetWarningPercent),
    specAmbiguity: policy.triggers.specAmbiguity,
    providerFailureEnabled: policy.triggers.providerFailureThreshold !== null,
    providerFailureThreshold: thresholdText(
      policy.triggers.providerFailureThreshold,
    ),
    ownerMessage: policy.triggers.ownerMessage,
    maxInterventionsPerCampaign: String(policy.maxInterventionsPerCampaign),
    interventionMode: policy.interventionMode,
    cooldownSeconds: String(policy.cooldownSeconds),
    escalateToOwner: policy.escalateToOwner,
  };
}

function optionalThreshold(
  enabled: boolean,
  value: string,
  field: string,
  t: Translate,
): { value: number | null; error: string | null } {
  if (!enabled) return { value: null, error: null };
  const parsed = parseIntegerField(
    value,
    1,
    SUPERVISOR_POLICY_LIMITS.triggerThreshold,
  );
  if (parsed === null) {
    return {
      value: null,
      error: t("agentRoles.validation.range", {
        field,
        min: 1,
        max: SUPERVISOR_POLICY_LIMITS.triggerThreshold,
      }),
    };
  }
  return { value: parsed, error: null };
}

export function supervisorDraftToPolicy(
  draft: SupervisorPolicyDraft,
): AgentSupervisorPolicy {
  return {
    enabled: draft.enabled,
    triggers: {
      stageTransition: draft.stageTransition,
      failedAttemptsThreshold: draft.failedAttemptsEnabled
        ? Number(draft.failedAttemptsThreshold)
        : null,
      repairThreshold: draft.repairEnabled
        ? Number(draft.repairThreshold)
        : null,
      noProgressPercent: draft.noProgressEnabled
        ? Number(draft.noProgressPercent)
        : null,
      noProgressDiagnoseAfterCheckpoints: Number(
        draft.noProgressDiagnoseAfterCheckpoints,
      ),
      reviewerBlocked: draft.reviewerBlocked,
      riskChange: draft.riskChange,
      budgetWarningPercent: Number(draft.budgetWarningPercent),
      specAmbiguity: draft.specAmbiguity,
      providerFailureThreshold: draft.providerFailureEnabled
        ? Number(draft.providerFailureThreshold)
        : null,
      ownerMessage: draft.ownerMessage,
    },
    maxInterventionsPerCampaign: Number(draft.maxInterventionsPerCampaign),
    interventionMode: draft.interventionMode,
    cooldownSeconds: Number(draft.cooldownSeconds),
    escalateToOwner: draft.escalateToOwner,
  };
}

export function validateSupervisorDraft(
  draft: SupervisorPolicyDraft,
  view: AgentSupervisorPolicyView,
  t: Translate,
): SupervisorPolicyErrors {
  const errors: SupervisorPolicyErrors = {};

  const failedAttempts = optionalThreshold(
    draft.failedAttemptsEnabled,
    draft.failedAttemptsThreshold,
    t("agentRoles.supervisor.failedAttempts"),
    t,
  );
  if (failedAttempts.error)
    errors.failedAttemptsThreshold = failedAttempts.error;

  const repair = optionalThreshold(
    draft.repairEnabled,
    draft.repairThreshold,
    t("agentRoles.supervisor.repairThreshold"),
    t,
  );
  if (repair.error) errors.repairThreshold = repair.error;

  const noProgress = optionalThreshold(
    draft.noProgressEnabled,
    draft.noProgressPercent,
    t("agentRoles.supervisor.noProgressPercent"),
    t,
  );
  if (noProgress.error) errors.noProgressPercent = noProgress.error;

  if (
    parseIntegerField(
      draft.noProgressDiagnoseAfterCheckpoints,
      1,
      SUPERVISOR_POLICY_LIMITS.triggerThreshold,
    ) === null
  ) {
    errors.noProgressDiagnoseAfterCheckpoints = t(
      "agentRoles.validation.range",
      {
        field: t("agentRoles.supervisor.noProgressDiagnoseAfter"),
        min: 1,
        max: SUPERVISOR_POLICY_LIMITS.triggerThreshold,
      },
    );
  }

  if (parseIntegerField(draft.budgetWarningPercent, 0, 100) === null) {
    errors.budgetWarningPercent = t("agentRoles.validation.range", {
      field: t("agentRoles.supervisor.budgetWarningPercent"),
      min: 0,
      max: 100,
    });
  }

  const providerFailure = optionalThreshold(
    draft.providerFailureEnabled,
    draft.providerFailureThreshold,
    t("agentRoles.supervisor.providerFailureThreshold"),
    t,
  );
  if (providerFailure.error) {
    errors.providerFailureThreshold = providerFailure.error;
  }

  if (
    parseIntegerField(
      draft.maxInterventionsPerCampaign,
      0,
      SUPERVISOR_POLICY_LIMITS.maxInterventionsPerCampaign,
    ) === null
  ) {
    errors.maxInterventionsPerCampaign = t("agentRoles.validation.range", {
      field: t("agentRoles.supervisor.maxInterventions"),
      min: 0,
      max: SUPERVISOR_POLICY_LIMITS.maxInterventionsPerCampaign,
    });
  }
  if (
    parseIntegerField(
      draft.cooldownSeconds,
      0,
      SUPERVISOR_POLICY_LIMITS.cooldownSeconds,
    ) === null
  ) {
    errors.cooldownSeconds = t("agentRoles.validation.range", {
      field: t("agentRoles.supervisor.cooldown"),
      min: 0,
      max: SUPERVISOR_POLICY_LIMITS.cooldownSeconds,
    });
  }

  const hasTrigger =
    draft.stageTransition ||
    draft.reviewerBlocked ||
    draft.riskChange ||
    draft.specAmbiguity ||
    draft.ownerMessage ||
    draft.failedAttemptsEnabled ||
    draft.repairEnabled ||
    draft.noProgressEnabled ||
    Number(draft.budgetWarningPercent) > 0 ||
    draft.providerFailureEnabled;
  if (draft.enabled && !hasTrigger) {
    errors.triggers = t("agentRoles.validation.supervisorTriggerRequired");
  }
  if (draft.enabled && draft.maxInterventionsPerCampaign === "0") {
    errors.maxInterventionsPerCampaign = t(
      "agentRoles.validation.supervisorInterventionsRequired",
    );
  }
  if (
    draft.enabled &&
    draft.interventionMode === "PROPOSAL_WITH_BOUNDED_PAUSE" &&
    draft.cooldownSeconds === "0"
  ) {
    errors.cooldownSeconds = t(
      "agentRoles.validation.supervisorCooldownRequired",
    );
  }
  if (draft.enabled && !view.route.executable) {
    errors.route = t("agentRoles.validation.supervisorRouteBlocked");
  }
  return errors;
}
