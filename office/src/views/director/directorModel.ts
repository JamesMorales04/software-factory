import type {
  AgenticAssurance,
  AgenticParticipantPlan,
  AgenticRequestDetail,
  AgenticRoute,
} from "../../coreApi";

/// Core reports an absent validated WorkGraph as a typed state, not as a
/// fabricated one-unit plan. The UI keeps an empty, clearly non-executable
/// participant shape so existing layout code stays total, while every pending
/// surface is driven by `participantState`/`workGraphState`.
const EMPTY_PARTICIPANT_PLAN: AgenticParticipantPlan = {
  route: "NO_AGENT",
  assurance: "NONE",
  assignments: [],
  contextPolicy: {
    compactAtPercent: 70,
    maxConsecutiveCompactions: 2,
    handoffAtStableMilestone: true,
    requireProbeAfterHandoff: true,
  },
  reasons: [],
  unitAssignments: [],
  reviewerCount: 0,
  reviewerRoles: [],
  reviewerAssignments: [],
};

export type NormalizedRequestDetail = AgenticRequestDetail & {
  participants: AgenticParticipantPlan;
};

export function withParticipantFallback(
  detail: AgenticRequestDetail,
): NormalizedRequestDetail {
  return detail.participants
    ? (detail as NormalizedRequestDetail)
    : { ...detail, participants: EMPTY_PARTICIPANT_PLAN };
}

export function routeTone(route: AgenticRoute) {
  switch (route) {
    case "NO_AGENT":
      return "neutral" as const;
    case "DIRECT":
      return "info" as const;
    case "DELEGATED":
      return "attention" as const;
    case "FORMAL_SPEC":
      return "success" as const;
    case "REPAIR":
      return "danger" as const;
  }
}

export function assuranceTone(assurance: AgenticAssurance) {
  switch (assurance) {
    case "NONE":
      return "neutral" as const;
    case "STANDARD":
      return "info" as const;
    case "ELEVATED":
      return "attention" as const;
    case "CRITICAL":
      return "danger" as const;
  }
}

export function reviewerReceiptTone(result: string) {
  if (result === "PASS") return "success" as const;
  if (result === "FAIL" || result === "CHANGES_REQUESTED") {
    return "danger" as const;
  }
  return "attention" as const;
}

export type PreparationPhase =
  | "PREPARING"
  | "WAITING_OWNER"
  | "REVIEW_REJECTED"
  | "RECOVERABLE_FAILURE"
  | "EXECUTING"
  | "TERMINAL"
  | "READY";

export function reviewerAssignmentsMatch(
  detail: AgenticRequestDetail,
): boolean {
  const roles = detail.participants?.reviewerRoles ?? [];
  const assignments = detail.participants?.reviewerAssignments ?? [];
  if (roles.length === 0) return assignments.length === 0;
  return (
    assignments.length === roles.length &&
    roles.every((role) => assignments.some((entry) => entry.role === role))
  );
}
