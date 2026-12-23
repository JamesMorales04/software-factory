import type {
  AgentFactsDto,
  AgentLeaseDto,
  AgentRoleConfigView,
  AgentSessionDto,
} from "../../coreApi";
import { formatTimestamp, shortId } from "../../format";
import { type MessageKey, useI18n } from "../../i18n";
import { StatusBadge } from "../office/StatusBadge";
import { Badge } from "../ui/Badge";
import { EmptyState, Panel } from "../ui/Surface";
import { roleFor } from "./agentRuntimeFormat";

const ROLE_CLASS_KEYS: Record<string, MessageKey> = {
  COORDINATION: "agentRuntime.roleClass.COORDINATION",
  ASSESSMENT: "agentRuntime.roleClass.ASSESSMENT",
  PLANNING: "agentRuntime.roleClass.PLANNING",
  SPECIFICATION: "agentRuntime.roleClass.SPECIFICATION",
  DISCOVERY: "agentRuntime.roleClass.DISCOVERY",
  IMPLEMENTATION: "agentRuntime.roleClass.IMPLEMENTATION",
  REPAIR: "agentRuntime.roleClass.REPAIR",
  REVIEW: "agentRuntime.roleClass.REVIEW",
  SUPERVISION: "agentRuntime.roleClass.SUPERVISION",
};

function roleClassLabel(
  roleClass: string,
  t: ReturnType<typeof useI18n>["t"],
): string {
  const key = ROLE_CLASS_KEYS[roleClass];
  return key ? t(key) : roleClass;
}

function revisionMap(
  value: Record<string, number | string>,
  t: ReturnType<typeof useI18n>["t"],
): string {
  const entries = Object.entries(value);
  if (entries.length === 0) return t("agentRuntime.value.none");
  return entries.map(([role, revision]) => `${role}: ${revision}`).join(" · ");
}

function pathList(
  values: string[],
  t: ReturnType<typeof useI18n>["t"],
): string {
  return values.length === 0 ? t("agentRuntime.value.none") : values.join(", ");
}

function skillsLabel(
  skills: AgentSessionDto["skillRevisions"],
  t: ReturnType<typeof useI18n>["t"],
): string {
  if (skills === undefined || skills === null) {
    return t("agentRuntime.value.notRecorded");
  }
  if (skills.length === 0) return t("agentRuntime.value.none");
  return skills
    .map((skill) => `${skill.skillId}@${skill.revisionId.slice(0, 8)}`)
    .join(", ");
}

function reviewerLabel(
  mode: AgentSessionDto["reviewerMode"],
  specialization: AgentSessionDto["reviewerSpecialization"],
  t: ReturnType<typeof useI18n>["t"],
): string {
  if (!mode && !specialization) return t("agentRuntime.value.notRecorded");
  return `${mode ?? t("agentRuntime.value.notRecorded")}${
    specialization ? ` · ${specialization}` : ""
  }`;
}

export function AgentRuntimeFacts({
  facts,
  sessions,
  leases,
  roles,
  rolesError,
}: {
  facts: AgentFactsDto | null;
  sessions: AgentSessionDto[];
  leases: AgentLeaseDto[];
  roles: AgentRoleConfigView[];
  rolesError: string | null;
}) {
  const { t } = useI18n();

  return (
    <>
      <Panel>
        <div className="section-heading">
          <h2>{t("agentRuntime.facts.title")}</h2>
          <span className="muted">{t("agentRuntime.facts.readOnly")}</span>
        </div>
        {facts === null ? (
          <EmptyState
            title={t("agentRuntime.facts.emptyTitle")}
            description={t("agentRuntime.facts.emptyDescription")}
          />
        ) : (
          <dl className="agent-runtime-facts">
            <div>
              <dt>{t("agentRuntime.facts.campaign")}</dt>
              <dd>
                <code>{facts.campaignId}</code>
              </dd>
            </div>
            <div>
              <dt>{t("agentRuntime.facts.project")}</dt>
              <dd>
                <code>{facts.projectId}</code>
              </dd>
            </div>
            <div>
              <dt>{t("agentRuntime.facts.operation")}</dt>
              <dd>
                <code>{facts.operationId}</code>
              </dd>
            </div>
            <div>
              <dt>{t("agentRuntime.facts.risk")}</dt>
              <dd>
                <Badge tone="attention">{facts.risk}</Badge>
              </dd>
            </div>
            <div>
              <dt>{t("agentRuntime.facts.assurance")}</dt>
              <dd>
                <Badge tone="info">{facts.assurance}</Badge>
              </dd>
            </div>
            <div>
              <dt>{t("agentRuntime.facts.maxOutputBytes")}</dt>
              <dd>{facts.maxOutputBytes.toLocaleString()}</dd>
            </div>
            <div>
              <dt>{t("agentRuntime.facts.runtimePolicyRevision")}</dt>
              <dd>{facts.runtimePolicyRevision}</dd>
            </div>
            <div>
              <dt>{t("agentRuntime.facts.supervisorPolicyRevision")}</dt>
              <dd>{facts.supervisorPolicyRevision}</dd>
            </div>
            <div>
              <dt>{t("agentRuntime.facts.createdBy")}</dt>
              <dd>{facts.createdBy}</dd>
            </div>
            <div>
              <dt>{t("agentRuntime.facts.createdAt")}</dt>
              <dd>{formatTimestamp(facts.createdAt)}</dd>
            </div>
            <div>
              <dt>{t("agentRuntime.facts.preparedAt")}</dt>
              <dd>
                {facts.preparedAt
                  ? formatTimestamp(facts.preparedAt)
                  : t("agentRuntime.value.notRecorded")}
              </dd>
            </div>
            <div>
              <dt>{t("agentRuntime.facts.allowedPaths")}</dt>
              <dd>{pathList(facts.allowedPaths, t)}</dd>
            </div>
            <div>
              <dt>{t("agentRuntime.facts.forbiddenPaths")}</dt>
              <dd>{pathList(facts.forbiddenPaths, t)}</dd>
            </div>
            <div>
              <dt>{t("agentRuntime.facts.toolPackRevisions")}</dt>
              <dd>{revisionMap(facts.toolPackRevisions, t)}</dd>
            </div>
            <div>
              <dt>{t("agentRuntime.facts.routeRevisions")}</dt>
              <dd>{revisionMap(facts.routeRevisions, t)}</dd>
            </div>
            <div>
              <dt>{t("agentRuntime.facts.definitionRevisions")}</dt>
              <dd>{revisionMap(facts.definitionRevisions, t)}</dd>
            </div>
          </dl>
        )}
      </Panel>

      <Panel>
        <div className="section-heading">
          <h2>{t("agentRuntime.sessions.title")}</h2>
          <span className="muted">
            {t("agentRuntime.sessions.hint", { count: sessions.length })}
          </span>
        </div>
        {rolesError && (
          <p className="ui-callout ui-callout--attention" role="status">
            {t("agentRuntime.sessions.definitionError", {
              error: rolesError,
            })}
          </p>
        )}
        {sessions.length === 0 ? (
          <EmptyState
            title={t("agentRuntime.sessions.emptyTitle")}
            description={t("agentRuntime.sessions.emptyDescription")}
          />
        ) : (
          <div className="table-responsive">
            <table>
              <caption className="ui-visually-hidden">
                {t("agentRuntime.sessions.caption")}
              </caption>
              <thead>
                <tr>
                  <th>{t("agentRuntime.sessions.role")}</th>
                  <th>{t("agentRuntime.sessions.session")}</th>
                  <th>{t("agentRuntime.sessions.state")}</th>
                  <th>{t("agentRuntime.sessions.identity")}</th>
                  <th>{t("agentRuntime.sessions.route")}</th>
                  <th>{t("agentRuntime.sessions.revisions")}</th>
                  <th>{t("agentRuntime.sessions.toolPack")}</th>
                  <th>{t("agentRuntime.sessions.definition")}</th>
                </tr>
              </thead>
              <tbody>
                {sessions.map((session) => {
                  const role = roleFor(session.role, roles);
                  return (
                    <tr key={session.sessionId}>
                      <td data-label={t("agentRuntime.sessions.role")}>
                        <strong>
                          {role?.definition.displayName ?? session.role}
                        </strong>
                        <span className="agent-runtime-note">
                          <code>{session.role}</code>
                        </span>
                      </td>
                      <td data-label={t("agentRuntime.sessions.session")}>
                        <code title={session.sessionId}>
                          {shortId(session.sessionId)}
                        </code>
                        <span className="agent-runtime-note">
                          {formatTimestamp(session.updatedAt)}
                        </span>
                      </td>
                      <td data-label={t("agentRuntime.sessions.state")}>
                        <StatusBadge status={session.state} />
                      </td>
                      <td data-label={t("agentRuntime.sessions.identity")}>
                        <span className="agent-runtime-note">
                          {t("agentRuntime.sessions.identityValue", {
                            identity: session.identityId,
                          })}
                        </span>
                        <span className="agent-runtime-note">
                          {t("agentRuntime.sessions.principalValue", {
                            principal: session.principalId,
                          })}
                        </span>
                      </td>
                      <td data-label={t("agentRuntime.sessions.route")}>
                        <code>
                          {session.provider}/{session.model}
                        </code>
                        <span className="agent-runtime-note">
                          {t("agentRuntime.sessions.routeRevision", {
                            revision: session.routeRevision,
                          })}
                        </span>
                      </td>
                      <td data-label={t("agentRuntime.sessions.revisions")}>
                        <span className="agent-runtime-note">
                          {t("agentRuntime.sessions.definitionRevision", {
                            revision: session.roleDefinitionRevision,
                          })}
                        </span>
                        <span className="agent-runtime-note">
                          {t("agentRuntime.sessions.promptBundle", {
                            revision:
                              session.promptBundleRevision ??
                              t("agentRuntime.value.notRecorded"),
                            hash: session.bundleSha256
                              ? shortId(session.bundleSha256, 12)
                              : t("agentRuntime.value.notRecorded"),
                          })}
                        </span>
                        <span className="agent-runtime-note">
                          {t("agentRuntime.sessions.outputSchema", {
                            schema:
                              session.outputSchemaId ??
                              t("agentRuntime.value.notRecorded"),
                            hash: session.schemaSha256
                              ? shortId(session.schemaSha256, 12)
                              : t("agentRuntime.value.notRecorded"),
                          })}
                        </span>
                        <span className="agent-runtime-note">
                          {t("agentRuntime.sessions.skills", {
                            skills: skillsLabel(session.skillRevisions, t),
                          })}
                        </span>
                        <span className="agent-runtime-note">
                          {t("agentRuntime.sessions.reviewer", {
                            reviewer: reviewerLabel(
                              session.reviewerMode,
                              session.reviewerSpecialization,
                              t,
                            ),
                          })}
                        </span>
                        {session.action && (
                          <span className="agent-runtime-note">
                            {t("agentRuntime.sessions.action", {
                              action: session.action,
                            })}
                          </span>
                        )}
                      </td>
                      <td data-label={t("agentRuntime.sessions.toolPack")}>
                        <code>{session.toolPack}</code>
                        <span className="agent-runtime-note">
                          {t("agentRuntime.sessions.toolPackReadOnly")}
                        </span>
                      </td>
                      <td data-label={t("agentRuntime.sessions.definition")}>
                        {role ? (
                          <>
                            <Badge tone="neutral">
                              {roleClassLabel(role.definition.roleClass, t)}
                            </Badge>
                            <span className="agent-runtime-note">
                              {t("agentRuntime.sessions.definitionFacts", {
                                readOnly: role.definition.readOnly
                                  ? t("agentRuntime.value.yes")
                                  : t("agentRuntime.value.no"),
                                writes: role.definition.writesArtifacts
                                  ? t("agentRuntime.value.yes")
                                  : t("agentRuntime.value.no"),
                                structured: role.definition
                                  .requiresStructuredOutput
                                  ? t("agentRuntime.value.yes")
                                  : t("agentRuntime.value.no"),
                                tools: role.definition.requiresToolCalls
                                  ? t("agentRuntime.value.yes")
                                  : t("agentRuntime.value.no"),
                              })}
                            </span>
                            <span className="agent-runtime-note">
                              {t("agentRuntime.sessions.authorityReadOnly")}
                            </span>
                          </>
                        ) : (
                          <span className="muted">
                            {t("agentRuntime.sessions.definitionMissing")}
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
      </Panel>

      <Panel>
        <div className="section-heading">
          <h2>{t("agentRuntime.leases.title")}</h2>
          <span className="muted">{t("agentRuntime.leases.hint")}</span>
        </div>
        {leases.length === 0 ? (
          <EmptyState
            title={t("agentRuntime.leases.emptyTitle")}
            description={t("agentRuntime.leases.emptyDescription")}
          />
        ) : (
          <div className="table-responsive">
            <table>
              <caption className="ui-visually-hidden">
                {t("agentRuntime.leases.caption")}
              </caption>
              <thead>
                <tr>
                  <th>{t("agentRuntime.leases.workUnit")}</th>
                  <th>{t("agentRuntime.leases.role")}</th>
                  <th>{t("agentRuntime.leases.session")}</th>
                  <th>{t("agentRuntime.leases.paths")}</th>
                  <th>{t("agentRuntime.leases.generation")}</th>
                  <th>{t("agentRuntime.leases.state")}</th>
                  <th>{t("agentRuntime.leases.expires")}</th>
                </tr>
              </thead>
              <tbody>
                {leases.map((lease) => (
                  <tr key={lease.leaseId}>
                    <td data-label={t("agentRuntime.leases.workUnit")}>
                      <code>{lease.workUnitId}</code>
                    </td>
                    <td data-label={t("agentRuntime.leases.role")}>
                      {lease.role}
                    </td>
                    <td data-label={t("agentRuntime.leases.session")}>
                      <code>{shortId(lease.sessionId)}</code>
                    </td>
                    <td data-label={t("agentRuntime.leases.paths")}>
                      {pathList(lease.paths, t)}
                    </td>
                    <td data-label={t("agentRuntime.leases.generation")}>
                      {lease.generation}
                    </td>
                    <td data-label={t("agentRuntime.leases.state")}>
                      <StatusBadge status={lease.state} />
                    </td>
                    <td
                      className="muted"
                      data-label={t("agentRuntime.leases.expires")}
                    >
                      {formatTimestamp(lease.expiresAt)}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </Panel>
    </>
  );
}
