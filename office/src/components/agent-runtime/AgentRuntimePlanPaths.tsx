import { useCallback, useEffect, useRef, useState } from "react";
import { CoreApiError, coreApi } from "../../coreApi";
import { shortId } from "../../format";
import { useI18n } from "../../i18n";
import { Badge } from "../ui/Badge";
import { Button } from "../ui/Button";
import { Panel } from "../ui/Surface";

export interface PlannedUnitPaths {
  id: string;
  title: string;
  paths: string[];
}

export interface ParsedPlanPaths {
  units: PlannedUnitPaths[];
  graphSha256: string;
}

function parsePlan(
  graphJson: string,
  graphSha256: string,
): ParsedPlanPaths | null {
  let value: unknown;
  try {
    value = JSON.parse(graphJson);
  } catch {
    return null;
  }
  if (typeof value !== "object" || value === null) return null;
  const record = value as Record<string, unknown>;
  if (!Array.isArray(record.units)) return null;
  const units: PlannedUnitPaths[] = [];
  for (const entry of record.units) {
    if (typeof entry !== "object" || entry === null) return null;
    const unit = entry as Record<string, unknown>;
    if (typeof unit.id !== "string" || unit.id.trim() === "") return null;
    if (!Array.isArray(unit.paths)) return null;
    if (!unit.paths.every((path) => typeof path === "string")) return null;
    units.push({
      id: unit.id,
      title: typeof unit.title === "string" ? unit.title : unit.id,
      paths: unit.paths,
    });
  }
  return { units, graphSha256 };
}

function errorText(cause: unknown, t: ReturnType<typeof useI18n>["t"]): string {
  if (cause instanceof CoreApiError) {
    return t("toolGrants.error.typed", {
      status: cause.status,
      code: cause.code ?? "—",
      message: cause.message,
    });
  }
  if (cause instanceof Error && cause.message !== "") return cause.message;
  return t("toolGrants.error.unknown");
}

export function AgentRuntimePlanPaths({
  requestId,
}: {
  requestId: string | null;
}) {
  const { t } = useI18n();
  const [plan, setPlan] = useState<ParsedPlanPaths | null>(null);
  const [loading, setLoading] = useState(requestId !== null);
  const [error, setError] = useState<string | null>(null);
  const mounted = useRef(true);

  const load = useCallback(async () => {
    if (!requestId) {
      setPlan(null);
      setError(null);
      setLoading(false);
      return;
    }
    setLoading(true);
    setError(null);
    try {
      const result = await coreApi.getAgenticPlan(requestId);
      if (!mounted.current) return;
      if (!result.graph) {
        setPlan(null);
        return;
      }
      const parsed = parsePlan(
        result.graph.graphJson,
        result.graph.graphSha256,
      );
      if (!parsed) {
        setPlan(null);
        setError(t("agentRuntime.planPaths.invalid"));
        return;
      }
      setPlan(parsed);
    } catch (cause) {
      if (mounted.current) setError(errorText(cause, t));
    } finally {
      if (mounted.current) setLoading(false);
    }
  }, [requestId, t]);

  useEffect(() => {
    mounted.current = true;
    void load();
    return () => {
      mounted.current = false;
    };
  }, [load]);

  return (
    <Panel data-testid="agent-runtime-plan-paths">
      <div className="agent-runtime-head">
        <div>
          <h2>{t("agentRuntime.planPaths.title")}</h2>
          <p className="muted">{t("agentRuntime.planPaths.description")}</p>
        </div>
        <div className="agent-runtime-badge-row">
          <Badge tone="neutral">{t("agentRuntime.planPaths.readOnly")}</Badge>
          {plan && (
            <span className="muted">
              {t("agentRuntime.planPaths.graphDigest", {
                digest: shortId(plan.graphSha256, 12),
              })}
            </span>
          )}
        </div>
      </div>

      {loading && (
        <p className="muted" role="status">
          {t("agentRuntime.planPaths.loading")}
        </p>
      )}
      {!loading && error && (
        <div className="ui-callout ui-callout--danger" role="alert">
          <p>{t("agentRuntime.planPaths.error", { error })}</p>
          <Button size="sm" onClick={() => void load()}>
            {t("common.retry")}
          </Button>
        </div>
      )}
      {!loading && !error && !requestId && (
        <p className="muted">{t("agentRuntime.planPaths.emptyNoRequest")}</p>
      )}
      {!loading && !error && requestId && plan === null && (
        <p className="muted">{t("agentRuntime.planPaths.emptyNoGraph")}</p>
      )}
      {!loading && !error && plan !== null && plan.units.length === 0 && (
        <p className="muted">{t("agentRuntime.planPaths.emptyNoGraph")}</p>
      )}
      {!loading && !error && plan !== null && plan.units.length > 0 && (
        <div className="table-responsive tool-grants-table">
          <table>
            <caption className="ui-visually-hidden">
              {t("agentRuntime.planPaths.title")}
            </caption>
            <thead>
              <tr>
                <th scope="col">{t("agentRuntime.planPaths.unit")}</th>
                <th scope="col">{t("agentRuntime.planPaths.titleColumn")}</th>
                <th scope="col">{t("agentRuntime.planPaths.paths")}</th>
              </tr>
            </thead>
            <tbody>
              {plan.units.map((unit) => (
                <tr key={unit.id}>
                  <th scope="row" data-label={t("agentRuntime.planPaths.unit")}>
                    <code>{unit.id}</code>
                  </th>
                  <td data-label={t("agentRuntime.planPaths.titleColumn")}>
                    {unit.title}
                  </td>
                  <td data-label={t("agentRuntime.planPaths.paths")}>
                    {unit.paths.length === 0 ? (
                      <span className="muted">
                        {t("agentRuntime.planPaths.noPaths")}
                      </span>
                    ) : (
                      <code>{unit.paths.join(", ")}</code>
                    )}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </Panel>
  );
}
