import type {
  AgentRoleConfigView,
  AgentRoleUsageDto,
  AgentSchedulerPolicyDto,
} from "../../coreApi";

export const TERMINAL_HANDOFF_STATES = new Set([
  "COMPLETED",
  "FAILED",
  "REJECTED",
  "CANCELLED",
  "EXPIRED",
]);

export const CANCELLABLE_HANDOFF_STATES = new Set([
  "CREATED",
  "VALIDATED",
  "DISPATCHED",
  "ACCEPTED",
  "RUNNING",
]);

export const DECIDABLE_PROPOSAL_STATES = new Set(["PENDING", "OWNER_REQUIRED"]);

export function prettyJson(value: string): string {
  try {
    return JSON.stringify(JSON.parse(value), null, 2);
  } catch {
    return value;
  }
}

export function roleFor(
  roleId: string,
  roles: AgentRoleConfigView[],
): AgentRoleConfigView | null {
  return roles.find((role) => role.role === roleId) ?? null;
}

export function sourceFor(
  policy: AgentSchedulerPolicyDto,
  field: keyof AgentSchedulerPolicyDto,
): string {
  return policy.sourceManifest[field] ?? policy.source;
}

export interface RoleUsageSummary {
  role: string;
  calls: number;
  measuredCalls: number;
  inputTokens: number;
  outputTokens: number;
  costMicros: number;
  latencyMs: number;
  outcomes: Record<string, number>;
}

export function summarizeUsage(usage: AgentRoleUsageDto[]): RoleUsageSummary[] {
  const byRole = new Map<string, RoleUsageSummary>();
  for (const entry of usage) {
    const summary = byRole.get(entry.role) ?? {
      role: entry.role,
      calls: 0,
      measuredCalls: 0,
      inputTokens: 0,
      outputTokens: 0,
      costMicros: 0,
      latencyMs: 0,
      outcomes: {},
    };
    summary.calls += 1;
    summary.outcomes[entry.outcome] =
      (summary.outcomes[entry.outcome] ?? 0) + 1;
    if (entry.usageKnown) {
      summary.measuredCalls += 1;
      summary.inputTokens += entry.inputTokens;
      summary.outputTokens += entry.outputTokens;
      summary.costMicros += entry.costMicros;
      summary.latencyMs += entry.latencyMs;
    }
    byRole.set(entry.role, summary);
  }
  return [...byRole.values()].sort((left, right) =>
    left.role.localeCompare(right.role),
  );
}

export function mapSummary(value: Record<string, number>): string {
  const entries = Object.entries(value);
  return entries.length === 0
    ? ""
    : entries.map(([key, count]) => `${key}: ${count}`).join(" · ");
}
