import type { AgentRoleConfigView } from "../../coreApi";
import { formatTimestamp } from "../../format";
import { useI18n } from "../../i18n";
import { Badge } from "../ui/Badge";
import { Button } from "../ui/Button";
import {
  CellLabel,
  ConcurrencySourceLabel,
  SourceBadge,
  VerificationBadge,
} from "./AgentRoleBadges";

export function AgentRoleMatrix({
  roles,
  selectedRole,
  onSelect,
  onProbe,
  probingRole,
  disabled,
}: {
  roles: AgentRoleConfigView[];
  selectedRole: string | null;
  onSelect: (role: string) => void;
  onProbe: (role: AgentRoleConfigView) => void;
  probingRole: string | null;
  disabled: boolean;
}) {
  const { t, formatNumber, locale } = useI18n();

  return (
    <section
      className="agent-roles-matrix"
      aria-label={t("agentRoles.matrix.caption")}
      // biome-ignore lint/a11y/noNoninteractiveTabindex: the matrix is a horizontally scrollable data region.
      tabIndex={0}
    >
      <table>
        <caption className="ui-visually-hidden">
          {t("agentRoles.matrix.caption")}
        </caption>
        <thead>
          <tr>
            <th scope="col">{t("agentRoles.matrix.role")}</th>
            <th scope="col">{t("agentRoles.matrix.state")}</th>
            <th scope="col">{t("agentRoles.matrix.route")}</th>
            <th scope="col">{t("agentRoles.matrix.limits")}</th>
            <th scope="col">{t("agentRoles.matrix.runtime")}</th>
            <th scope="col">{t("agentRoles.matrix.fallback")}</th>
            <th scope="col">{t("agentRoles.matrix.toolPack")}</th>
            <th scope="col">{t("agentRoles.matrix.capability")}</th>
            <th scope="col">{t("agentRoles.matrix.actions")}</th>
          </tr>
        </thead>
        <tbody>
          {roles.map((role) => {
            const route = role.effectiveRoute;
            const selected = role.role === selectedRole;
            return (
              <tr
                key={role.role}
                className={selected ? "agent-role-row--selected" : undefined}
              >
                <th scope="row">
                  <span className="agent-role-name">
                    {role.definition.displayName}
                    {selected && (
                      <Badge tone="info">
                        {t("agentRoles.matrix.editing")}
                      </Badge>
                    )}
                  </span>
                  <span className="agent-role-role-id">
                    <code>{role.role}</code> · {role.definition.roleClass}
                  </span>
                </th>
                <td>
                  <CellLabel>{t("agentRoles.matrix.state")}</CellLabel>
                  <span className="agent-role-badges">
                    <Badge tone={route.enabled ? "success" : "neutral"}>
                      {route.enabled
                        ? t("agentRoles.state.enabled")
                        : t("agentRoles.state.disabled")}
                    </Badge>
                    <Badge tone={role.isDefault ? "info" : "accent"}>
                      {role.isDefault
                        ? t("agentRoles.state.usingDefault")
                        : t("agentRoles.state.override")}
                    </Badge>
                    <Badge tone={role.executable ? "success" : "attention"}>
                      {role.executable
                        ? t("agentRoles.state.executable")
                        : t("agentRoles.state.blocked")}
                    </Badge>
                  </span>
                  <span className="agent-role-note">
                    {role.blockers.length > 0
                      ? t("agentRoles.matrix.blockerCount", {
                          count: role.blockers.length,
                        })
                      : t("agentRoles.matrix.noBlockers")}
                  </span>
                  <span className="agent-role-source-row">
                    <SourceBadge source={role.fieldSources.enabled} />
                  </span>
                </td>
                <td>
                  <CellLabel>{t("agentRoles.matrix.route")}</CellLabel>
                  {route.provider === "" && route.model === "" ? (
                    <span className="muted">
                      {t("agentRoles.state.notConfigured")}
                    </span>
                  ) : (
                    <>
                      <code>
                        {route.provider || "—"}/{route.model || "—"}
                      </code>
                      <span className="agent-role-note">
                        {t("agentRoles.matrix.thinking", {
                          thinking: route.thinking,
                        })}
                      </span>
                      <span className="agent-role-source-row">
                        {[
                          ...new Set([
                            role.fieldSources.provider,
                            role.fieldSources.model,
                            role.fieldSources.thinking,
                          ]),
                        ].map((source) => (
                          <SourceBadge key={source} source={source} />
                        ))}
                      </span>
                    </>
                  )}
                </td>
                <td>
                  <CellLabel>{t("agentRoles.matrix.limits")}</CellLabel>
                  <span>
                    {t("agentRoles.matrix.tokenLimits", {
                      input: formatNumber(route.maxInputTokens),
                      output: formatNumber(route.maxOutputTokens),
                    })}
                  </span>
                  <span className="agent-role-note">
                    {t("agentRoles.matrix.limitUnits", {
                      timeout: route.timeoutSeconds,
                      retries: route.maxRetries,
                    })}
                  </span>
                  <span className="agent-role-source-row">
                    {[
                      ...new Set([
                        role.fieldSources.maxInputTokens,
                        role.fieldSources.maxOutputTokens,
                      ]),
                    ].map((source) => (
                      <SourceBadge key={source} source={source} />
                    ))}
                  </span>
                </td>
                <td>
                  <CellLabel>{t("agentRoles.matrix.runtime")}</CellLabel>
                  <span>
                    {t("agentRoles.matrix.concurrency", {
                      effective: formatNumber(role.effectiveMaxConcurrency),
                      configured: formatNumber(
                        role.configuredRoute.maxConcurrency,
                      ),
                    })}
                  </span>
                  <span className="agent-role-note">
                    <ConcurrencySourceLabel
                      source={role.concurrencyLimitSource}
                    />
                  </span>
                  <span className="agent-role-source-row">
                    <SourceBadge source={role.fieldSources.maxConcurrency} />
                  </span>
                </td>
                <td>
                  <CellLabel>{t("agentRoles.matrix.fallback")}</CellLabel>
                  <Badge
                    tone={
                      route.fallbackPolicy === "DECLARED_ROUTE"
                        ? "attention"
                        : "neutral"
                    }
                  >
                    {route.fallbackPolicy === "DECLARED_ROUTE"
                      ? t("agentRoles.fallback.declared")
                      : t("agentRoles.fallback.failClosed")}
                  </Badge>
                  {route.fallback && (
                    <span className="agent-role-note">
                      <code>
                        {route.fallback.provider}/{route.fallback.model}
                      </code>
                    </span>
                  )}
                  <span className="agent-role-source-row">
                    <SourceBadge source={role.fieldSources.fallbackPolicy} />
                    <SourceBadge source={role.fieldSources.fallback} />
                  </span>
                </td>
                <td>
                  <CellLabel>{t("agentRoles.matrix.toolPack")}</CellLabel>
                  <code>{route.toolPack}</code>
                  <span className="agent-role-note">
                    {t("agentRoles.matrix.readOnly")}
                  </span>
                  <span className="agent-role-source-row">
                    <SourceBadge source={role.fieldSources.toolPack} />
                  </span>
                </td>
                <td>
                  <CellLabel>{t("agentRoles.matrix.capability")}</CellLabel>
                  {role.capabilities ? (
                    <>
                      <VerificationBadge
                        state={role.capabilities.verificationState}
                      />
                      <span className="agent-role-note">
                        {role.capabilities.lastProbeAt
                          ? t("agentRoles.matrix.lastProbe", {
                              date: formatTimestamp(
                                role.capabilities.lastProbeAt,
                                locale,
                              ),
                            })
                          : t("agentRoles.matrix.neverProbed")}
                      </span>
                    </>
                  ) : (
                    <Badge tone="neutral">
                      {t("agentRoles.capability.UNVERIFIED")}
                    </Badge>
                  )}
                  <span className="agent-role-source-row">
                    <SourceBadge source="MODEL_CAPABILITY" />
                  </span>
                </td>
                <td className="agent-role-row-action">
                  <CellLabel>{t("agentRoles.matrix.actions")}</CellLabel>
                  <div className="row">
                    <Button
                      size="sm"
                      disabled={disabled}
                      onClick={() => onSelect(role.role)}
                    >
                      {t("agentRoles.matrix.edit")}
                    </Button>
                    <Button
                      size="sm"
                      busy={probingRole === role.role}
                      disabled={
                        disabled ||
                        probingRole !== null ||
                        role.capabilities === null ||
                        route.provider === "" ||
                        route.model === ""
                      }
                      onClick={() => onProbe(role)}
                    >
                      {probingRole === role.role
                        ? t("agentRoles.probe.running")
                        : t("agentRoles.probe.run")}
                    </Button>
                  </div>
                  {(role.capabilities === null ||
                    route.provider === "" ||
                    route.model === "") && (
                    <span className="agent-role-note">
                      {route.provider === "" || route.model === ""
                        ? t("agentRoles.probe.configureRouteShort")
                        : t("agentRoles.probe.noCapabilityShort")}
                    </span>
                  )}
                </td>
              </tr>
            );
          })}
        </tbody>
      </table>
      <p className="muted agent-roles-matrix-note">
        <SourceBadge source="ROLE_DEFINITION" />{" "}
        {t("agentRoles.matrix.sourceNote")}
      </p>
    </section>
  );
}
