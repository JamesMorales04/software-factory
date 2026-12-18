import type { AgentToolRequestResolution } from "../../generated/agentTools";
import type { MessageKey } from "../../i18n";

export interface OwnerDecisionOutcome {
  approved: boolean;
  denied: boolean;
  grantReturned: boolean;
  noticeKey: MessageKey;
}

/**
 * Derives the Office notice from Core's durable decision response. A click is
 * never evidence that Core approved a request or issued a grant.
 */
export function ownerDecisionOutcome(
  resolution: AgentToolRequestResolution,
): OwnerDecisionOutcome {
  const ownerState = resolution.ownerRequest?.state ?? "";
  const requestState = resolution.request.state;
  const approved =
    ownerState === "APPROVED" ||
    (ownerState === "" && requestState === "RESOLVED");
  const denied =
    ownerState === "DENIED" || (ownerState === "" && requestState === "DENIED");
  const grantReturned = resolution.grant !== null;
  if (approved) {
    return {
      approved: true,
      denied: false,
      grantReturned,
      noticeKey: grantReturned
        ? "toolGrants.owner.approvedGrantNotice"
        : "toolGrants.owner.approvedNoGrantNotice",
    };
  }
  if (denied) {
    return {
      approved: false,
      denied: true,
      grantReturned: false,
      noticeKey: "toolGrants.owner.deniedNotice",
    };
  }
  return {
    approved: false,
    denied: false,
    grantReturned,
    noticeKey: "toolGrants.owner.unknownDecisionNotice",
  };
}
