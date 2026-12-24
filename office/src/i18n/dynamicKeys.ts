/**
 * Message key prefixes composed at runtime from Core-reported enum values.
 * The catalog usage gate treats every catalog key matching one of these
 * prefixes as referenced, and fails if a prefix covers no catalog key.
 */
export const DYNAMIC_MESSAGE_KEY_PREFIXES = [
  "agentRoles.thinking.",
  "director.reviewerRole.",
  "execProfiles.category.",
  "execProfiles.progress.",
  "execProfiles.reviewPolicy.mode.",
  "issues.board.",
  "request.state.",
  "toolGrants.classHelp.",
  "toolGrants.grantState.",
  "toolGrants.ownerState.",
] as const;
