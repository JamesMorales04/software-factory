import type { ReactNode } from "react";
import type { Gate, QualityReceipt, QualityRole } from "../../coreApi";
import type { useI18n } from "../../i18n";

export const CAMPAIGN_TAB_IDS = [
  "overview",
  "workgraph",
  "execution",
  "candidates",
  "evidence",
  "gate",
  "agentRuntime",
  "budget",
  "events",
] as const;
export type CampaignTabId = (typeof CAMPAIGN_TAB_IDS)[number];

export function countStatuses(
  items: { status: string }[],
): Record<string, number> {
  const counts: Record<string, number> = {};
  for (const item of items) {
    counts[item.status] = (counts[item.status] ?? 0) + 1;
  }
  return counts;
}

export function summarizeCounts(
  counts: Record<string, number>,
  t: ReturnType<typeof useI18n>["t"],
): string {
  const entries = Object.entries(counts);
  if (entries.length === 0) return t("campaignDetail.summary.none");
  return entries
    .map(
      ([status, count]) =>
        `${count} ${status.toLowerCase().replaceAll("_", " ")}`,
    )
    .join(" · ");
}

export function summarizeReceipts(
  candidateIds: string[],
  receipts: Record<string, QualityReceipt[]>,
  role: QualityRole,
  t: ReturnType<typeof useI18n>["t"],
): string {
  if (candidateIds.length === 0) return t("campaignDetail.waitingCandidate");
  const results: Record<string, number> = {};
  let recorded = 0;
  for (const candidateId of candidateIds) {
    const receipt = (receipts[candidateId] ?? []).find(
      (item) => item.role === role,
    );
    if (receipt) {
      recorded += 1;
      results[receipt.result] = (results[receipt.result] ?? 0) + 1;
    }
  }
  const detail = Object.entries(results)
    .map(([result, count]) => `${count} ${result}`)
    .join(" · ");
  return t("campaignDetail.receiptsRecorded", {
    recorded,
    total: candidateIds.length,
    detail: detail ? ` · ${detail}` : "",
  });
}

export function executionModeLabel(
  mode: string,
  t: ReturnType<typeof useI18n>["t"],
): string {
  if (mode === "FIXTURE") return t("campaignDetail.executionMode.fixture");
  if (mode === "TRUSTED_LOCAL_PROVIDER")
    return t("campaignDetail.executionMode.trustedLocal");
  return mode;
}

export function formatStringList(
  values: string[] | null | undefined,
  t: ReturnType<typeof useI18n>["t"],
): string {
  if (!Array.isArray(values)) return t("common.none");
  const present = values.filter((value) => value !== "");
  return present.length === 0 ? t("common.none") : present.join(", ");
}

export function summarizeGates(
  candidateIds: string[],
  gates: Record<string, Gate | null>,
  t: ReturnType<typeof useI18n>["t"],
): string {
  if (candidateIds.length === 0) return t("campaignDetail.waitingCandidate");
  const outcomes: Record<string, number> = {};
  let decided = 0;
  for (const candidateId of candidateIds) {
    const gate = gates[candidateId];
    if (gate) {
      decided += 1;
      outcomes[gate.outcome] = (outcomes[gate.outcome] ?? 0) + 1;
    }
  }
  const detail = Object.entries(outcomes)
    .map(([outcome, count]) => `${count} ${outcome}`)
    .join(" · ");
  return t("campaignDetail.gatesDecided", {
    decided,
    total: candidateIds.length,
    detail: detail ? ` · ${detail}` : " · PENDING",
  });
}

export function BudgetRow({
  label,
  value,
  warning = false,
}: {
  label: string;
  value: string;
  warning?: boolean;
}) {
  return (
    <>
      <dt>{label}</dt>
      <dd className={warning ? "warning" : undefined}>{value}</dd>
    </>
  );
}

export function TabPanel({
  id,
  children,
}: {
  id: CampaignTabId;
  children: ReactNode;
}) {
  return (
    <div
      className="campaign-tab-panel"
      id={`panel-${id}`}
      role="tabpanel"
      aria-labelledby={`tab-${id}`}
    >
      {children}
    </div>
  );
}
