import type {
  AgentToolAcquisitionPolicy,
  MissingToolAction,
  ToolCapabilityClass,
} from "../../coreApi";
import type { Translate } from "../../i18n";
import { parseIntegerField } from "../agent-roles/agentRoleDraft";

export const TOOL_CAPABILITY_CLASSES: ToolCapabilityClass[] = [
  "READ_REPOSITORY",
  "WRITE_SCOPED",
  "EXECUTE_FROZEN",
  "EXECUTE_ARBITRARY",
  "MCP_READONLY",
  "NETWORK",
  "SECRETS",
  "NEW_MCP_SERVER",
  "EXTERNAL_SIDE_EFFECT",
];

/**
 * Core requires these capability classes to remain Owner-granted. Moving one
 * to automatic would remove the Owner approval gate, so the editor never
 * offers AUTO for them and the policy API rejects such a revision.
 */
export const OWNER_ONLY_CLASSES: ToolCapabilityClass[] = [
  "NETWORK",
  "SECRETS",
  "EXECUTE_ARBITRARY",
];

export function isOwnerOnlyClass(classId: ToolCapabilityClass): boolean {
  return OWNER_ONLY_CLASSES.includes(classId);
}

export const TOOL_GRANT_STATES = [
  "ACTIVE",
  "CONSUMED",
  "EXPIRED",
  "REVOKED",
] as const;

export const TOOL_OWNER_REQUEST_STATES = [
  "PENDING",
  "APPROVED",
  "DENIED",
  "EXPIRED",
] as const;

export const TOOL_MISSING_ACTIONS: MissingToolAction[] = [
  "AUTO_GRANT_THEN_REPLAN",
  "REPLAN_THEN_ESCALATE",
  "BLOCK",
];

export const TOOL_GRANT_LIMITS = {
  maxGrantsPerAttempt: 65_535,
  grantTtlSecs: 86_400,
  maxTtlSecs: 86_400,
  maxReplansBeforeEscalation: 1_000_000,
} as const;

export type ToolClassDisposition = "AUTO" | "OWNER";

export interface ToolGrantPolicyDraft {
  enabled: boolean;
  trustedSources: string[];
  dispositions: Record<ToolCapabilityClass, ToolClassDisposition>;
  maxGrantsPerAttempt: string;
  grantTtlSecs: string;
  maxTtlSecs: string;
  maxReplansBeforeEscalation: string;
  onMissingTool: MissingToolAction;
}

type ToolGrantPolicyField =
  | "trustedSources"
  | "autoGrantClasses"
  | "ownerGrantClasses"
  | "maxGrantsPerAttempt"
  | "grantTtlSecs"
  | "maxTtlSecs"
  | "maxReplansBeforeEscalation"
  | "onMissingTool";

export type ToolGrantPolicyErrors = Partial<
  Record<ToolGrantPolicyField, string>
>;

export function toolGrantPolicyDraftFromPolicy(
  policy: AgentToolAcquisitionPolicy,
): ToolGrantPolicyDraft {
  const dispositions = Object.fromEntries(
    TOOL_CAPABILITY_CLASSES.map((classId) => [
      classId,
      policy.ownerGrantClasses.includes(classId) ? "OWNER" : "AUTO",
    ]),
  ) as Record<ToolCapabilityClass, ToolClassDisposition>;
  return {
    enabled: policy.enabled,
    trustedSources: [...policy.trustedSources],
    dispositions,
    maxGrantsPerAttempt:
      policy.maxGrantsPerAttempt === null
        ? ""
        : String(policy.maxGrantsPerAttempt),
    grantTtlSecs: String(policy.grantTtlSecs),
    maxTtlSecs: String(policy.maxTtlSecs),
    maxReplansBeforeEscalation:
      policy.maxReplansBeforeEscalation === null
        ? ""
        : String(policy.maxReplansBeforeEscalation),
    onMissingTool: policy.onMissingTool,
  };
}

export function toolGrantPolicyFromDraft(
  draft: ToolGrantPolicyDraft,
): AgentToolAcquisitionPolicy {
  const autoGrantClasses: ToolCapabilityClass[] = [];
  const ownerGrantClasses: ToolCapabilityClass[] = [];
  for (const classId of TOOL_CAPABILITY_CLASSES) {
    if (draft.dispositions[classId] === "OWNER") {
      ownerGrantClasses.push(classId);
    } else {
      autoGrantClasses.push(classId);
    }
  }
  return {
    enabled: draft.enabled,
    trustedSources: [...draft.trustedSources],
    autoGrantClasses,
    ownerGrantClasses,
    maxGrantsPerAttempt:
      draft.maxGrantsPerAttempt.trim() === ""
        ? null
        : Number(draft.maxGrantsPerAttempt),
    grantTtlSecs: Number(draft.grantTtlSecs),
    maxTtlSecs: Number(draft.maxTtlSecs),
    maxReplansBeforeEscalation:
      draft.maxReplansBeforeEscalation.trim() === ""
        ? null
        : Number(draft.maxReplansBeforeEscalation),
    onMissingTool: draft.onMissingTool,
  };
}

export function validateToolGrantDraft(
  draft: ToolGrantPolicyDraft,
  t: Translate,
): ToolGrantPolicyErrors {
  const errors: ToolGrantPolicyErrors = {};
  if (draft.trustedSources.length > 32) {
    errors.trustedSources = t("toolGrants.policy.validation.tooManySources");
  }
  if (draft.trustedSources.some((source) => source.trim() === "")) {
    errors.trustedSources = t("toolGrants.policy.validation.sourceIdentity");
  }
  for (const classId of TOOL_CAPABILITY_CLASSES) {
    const disposition = draft.dispositions[classId];
    if (disposition !== "AUTO" && disposition !== "OWNER") {
      errors.autoGrantClasses = t(
        "toolGrants.policy.validation.classesExhaustive",
      );
      break;
    }
  }
  if (
    OWNER_ONLY_CLASSES.some(
      (classId) => draft.dispositions[classId] !== "OWNER",
    )
  ) {
    errors.ownerGrantClasses = t(
      "toolGrants.policy.validation.ownerOnlyRequired",
    );
  }
  const numericChecks: Array<{
    field:
      | "maxGrantsPerAttempt"
      | "grantTtlSecs"
      | "maxTtlSecs"
      | "maxReplansBeforeEscalation";
    label: string;
    min: number;
    max: number;
  }> = [
    {
      field: "grantTtlSecs",
      label: t("toolGrants.policy.grantTtlSecs"),
      min: 1,
      max: TOOL_GRANT_LIMITS.grantTtlSecs,
    },
    {
      field: "maxTtlSecs",
      label: t("toolGrants.policy.maxTtlSecs"),
      min: 1,
      max: TOOL_GRANT_LIMITS.maxTtlSecs,
    },
  ];
  for (const check of numericChecks) {
    if (parseIntegerField(draft[check.field], check.min, check.max) === null) {
      errors[check.field] = t("toolGrants.policy.validation.range", {
        field: check.label,
        min: check.min,
        max: check.max,
      });
    }
  }
  // Optional visible budgets: empty string means null (unlimited).
  for (const [field, label, min, max] of [
    [
      "maxGrantsPerAttempt",
      t("toolGrants.policy.maxGrantsPerAttempt"),
      1,
      TOOL_GRANT_LIMITS.maxGrantsPerAttempt,
    ],
    [
      "maxReplansBeforeEscalation",
      t("toolGrants.policy.maxReplansBeforeEscalation"),
      0,
      TOOL_GRANT_LIMITS.maxReplansBeforeEscalation,
    ],
  ] as const) {
    if (
      draft[field].trim() !== "" &&
      parseIntegerField(draft[field], min, max) === null
    ) {
      errors[field] = t("toolGrants.policy.validation.range", {
        field: label,
        min,
        max,
      });
    }
  }
  const grantTtl = parseIntegerField(
    draft.grantTtlSecs,
    1,
    TOOL_GRANT_LIMITS.grantTtlSecs,
  );
  const maxTtl = parseIntegerField(
    draft.maxTtlSecs,
    1,
    TOOL_GRANT_LIMITS.maxTtlSecs,
  );
  if (
    grantTtl !== null &&
    maxTtl !== null &&
    maxTtl < grantTtl &&
    errors.maxTtlSecs === undefined
  ) {
    errors.maxTtlSecs = t("toolGrants.policy.validation.ttlOrder", {
      grantTtl,
    });
  }
  return errors;
}

export function policyIsSeededDefault(
  sourceManifest: Record<string, string>,
): boolean {
  const values = Object.values(sourceManifest);
  return (
    values.length > 0 && values.every((value) => value === "SEEDED_DEFAULT")
  );
}
