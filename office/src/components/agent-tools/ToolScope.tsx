import type { ToolGrantScope } from "../../coreApi";
import { useI18n } from "../../i18n";

function boundedList(values: string[], compact: boolean): string[] {
  if (!compact || values.length <= 3) return values;
  return [...values.slice(0, 3), `+${values.length - 3}`];
}

export function ToolScopeSummary({
  scope,
  compact = true,
}: {
  scope: ToolGrantScope;
  compact?: boolean;
}) {
  const { t } = useI18n();
  const empty =
    scope.paths.length === 0 &&
    scope.argv.length === 0 &&
    scope.urls.length === 0 &&
    scope.leaseId === null &&
    !scope.network;
  if (empty) {
    return <span className="muted">{t("toolGrants.scope.none")}</span>;
  }
  return (
    <div className="tool-grants-scope">
      {scope.paths.length > 0 && (
        <p>
          <span className="muted">{t("toolGrants.scope.paths")}: </span>
          <code title={scope.paths.join(", ")}>
            {boundedList(scope.paths, compact).join(", ")}
          </code>
        </p>
      )}
      {scope.argv.length > 0 && (
        <p>
          <span className="muted">{t("toolGrants.scope.argv")}: </span>
          <code title={scope.argv.map((argv) => argv.join(" ")).join(" | ")}>
            {boundedList(
              scope.argv.map((argv) => argv.join(" ")),
              compact,
            ).join(" | ")}
          </code>
        </p>
      )}
      {scope.urls.length > 0 && (
        <p>
          <span className="muted">{t("toolGrants.scope.urls")}: </span>
          <code title={scope.urls.join(", ")}>
            {boundedList(scope.urls, compact).join(", ")}
          </code>
        </p>
      )}
      {scope.leaseId !== null && (
        <p>
          <span className="muted">{t("toolGrants.scope.lease")}: </span>
          <code>{scope.leaseId}</code>
        </p>
      )}
      {scope.network && (
        <p>
          <span className="muted">{t("toolGrants.scope.network")}</span>
        </p>
      )}
    </div>
  );
}
