import type {
  AgentRoleConfigView,
  ReviewerSpecialization,
} from "../../coreApi";
import { formatTimestamp } from "../../format";
import { type MessageKey, useI18n } from "../../i18n";
import { Badge } from "../ui/Badge";
import { Panel } from "../ui/Surface";

export const REVIEWER_SPECIALIZATIONS: ReviewerSpecialization[] = [
  "functional",
  "architecture",
  "code_quality",
  "security",
  "testing",
  "operability",
];

const LABEL_KEYS: Record<ReviewerSpecialization, MessageKey> = {
  functional: "agentRoles.reviewer.specialization.functional",
  architecture: "agentRoles.reviewer.specialization.architecture",
  code_quality: "agentRoles.reviewer.specialization.code_quality",
  security: "agentRoles.reviewer.specialization.security",
  testing: "agentRoles.reviewer.specialization.testing",
  operability: "agentRoles.reviewer.specialization.operability",
};

export function ReviewerOverrides({ role }: { role: AgentRoleConfigView }) {
  const { t } = useI18n();
  const overrides = role.reviewerSpecializationOverrides;
  const baseRoute = role.effectiveRoute;

  return (
    <Panel className="agent-role-editor" data-testid="reviewer-overrides">
      <div className="section-heading">
        <div>
          <h3>{t("agentRoles.reviewer.title")}</h3>
          <p className="muted">{t("agentRoles.reviewer.description")}</p>
        </div>
        <Badge tone="info">
          {t("agentRoles.reviewer.baseRoute")}: {baseRoute.provider || "—"}/
          {baseRoute.model || "—"}
        </Badge>
      </div>
      {overrides === undefined || overrides === null ? (
        <p className="muted" role="status">
          {t("agentRoles.reviewer.notExposed")}
        </p>
      ) : (
        <div className="table-responsive">
          <table>
            <caption className="ui-visually-hidden">
              {t("agentRoles.reviewer.title")}
            </caption>
            <thead>
              <tr>
                <th scope="col">{t("agentRoles.reviewer.specialization")}</th>
                <th scope="col">{t("agentRoles.reviewer.effectiveRoute")}</th>
                <th scope="col">{t("agentRoles.reviewer.source")}</th>
              </tr>
            </thead>
            <tbody>
              {REVIEWER_SPECIALIZATIONS.map((specialization) => {
                const override = overrides.find(
                  (entry) => entry.specialization === specialization,
                );
                return (
                  <tr key={specialization}>
                    <th scope="row">
                      {t(LABEL_KEYS[specialization])}{" "}
                      <code>{specialization}</code>
                    </th>
                    <td>
                      <code>
                        {override
                          ? `${override.provider}/${override.model}`
                          : `${baseRoute.provider || "—"}/${baseRoute.model || "—"}`}
                      </code>
                      <span className="agent-role-note">
                        {override
                          ? t("agentRoles.reviewer.override")
                          : t("agentRoles.reviewer.inherited")}
                      </span>
                    </td>
                    <td>
                      {override ? (
                        <>
                          <Badge tone="accent">{override.source}</Badge>
                          <span className="agent-role-note">
                            {t("agentRoles.editor.revision", {
                              revision: override.revision,
                            })}{" "}
                            · {formatTimestamp(override.updatedAt)}
                          </span>
                        </>
                      ) : (
                        <span className="muted">
                          {t("agentRoles.reviewer.inherited")}
                        </span>
                      )}
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}
      <p className="muted">{t("agentRoles.reviewer.readOnlyNote")}</p>
    </Panel>
  );
}
