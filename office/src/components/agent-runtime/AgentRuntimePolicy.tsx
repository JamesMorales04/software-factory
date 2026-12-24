import type { AgentSchedulerPolicyDto } from "../../coreApi";
import { formatTimestamp } from "../../format";
import { useI18n } from "../../i18n";
import { Badge } from "../ui/Badge";
import { Panel } from "../ui/Surface";
import { sourceFor } from "./agentRuntimeFormat";

function LimitRow({
  label,
  value,
  source,
  help,
}: {
  label: string;
  value: string;
  source: string;
  help?: string;
}) {
  return (
    <div>
      <dt>{label}</dt>
      <dd>
        <span className="agent-runtime-limit-value">{value}</span>
        <Badge tone="neutral">{source}</Badge>
        {help && <span className="agent-runtime-note">{help}</span>}
      </dd>
    </div>
  );
}

export function AgentRuntimePolicy({
  policy,
}: {
  policy: AgentSchedulerPolicyDto;
}) {
  const { t, locale, formatNumber } = useI18n();
  return (
    <Panel>
      <div className="section-heading">
        <h2>{t("agentRuntime.policy.title")}</h2>
        <span className="muted">{t("agentRuntime.policy.hint")}</span>
      </div>
      <p className="muted">
        {t("agentRuntime.policy.revision", {
          revision: policy.revision,
          source: policy.source,
        })}
      </p>
      <dl className="agent-runtime-facts">
        <LimitRow
          label={t("agentRuntime.policy.maxOpenHandoffs")}
          value={String(policy.maxOpenHandoffs)}
          source={sourceFor(policy, "maxOpenHandoffs")}
        />
        <LimitRow
          label={t("agentRuntime.policy.maxHandoffDepth")}
          value={String(policy.maxHandoffDepth)}
          source={sourceFor(policy, "maxHandoffDepth")}
        />
        <LimitRow
          label={t("agentRuntime.policy.maxHandoffBytes")}
          value={formatNumber(policy.maxHandoffBytes)}
          source={sourceFor(policy, "maxHandoffBytes")}
        />
        <LimitRow
          label={t("agentRuntime.policy.handoffTtlSeconds")}
          value={String(policy.handoffTtlSeconds)}
          source={sourceFor(policy, "handoffTtlSeconds")}
        />
        <LimitRow
          label={t("agentRuntime.policy.leaseTtlSeconds")}
          value={String(policy.leaseTtlSeconds)}
          source={sourceFor(policy, "leaseTtlSeconds")}
        />
        <LimitRow
          label={t("agentRuntime.policy.leaseRenewalGraceSeconds")}
          value={String(policy.leaseRenewalGraceSeconds)}
          source={sourceFor(policy, "leaseRenewalGraceSeconds")}
        />
        <LimitRow
          label={t("agentRuntime.policy.sessionIdleTimeoutSeconds")}
          value={String(policy.sessionIdleTimeoutSeconds)}
          source={sourceFor(policy, "sessionIdleTimeoutSeconds")}
        />
        <LimitRow
          label={t("agentRuntime.policy.streamingModelGuardSeconds")}
          value={String(policy.streamingModelGuardSeconds)}
          source={sourceFor(policy, "streamingModelGuardSeconds")}
          help={t("agentRuntime.policy.streamingGuardHelp")}
        />
        <LimitRow
          label={t("agentRuntime.policy.nonStreamingModelGuard")}
          value={policy.nonStreamingModelGuard}
          source={sourceFor(policy, "nonStreamingModelGuard")}
          help={t("agentRuntime.policy.nonStreamingGuardHelp")}
        />
        <LimitRow
          label={t("agentRuntime.policy.cancelGraceSeconds")}
          value={String(policy.cancelGraceSeconds)}
          source={sourceFor(policy, "cancelGraceSeconds")}
        />
      </dl>
      <div className="agent-runtime-policy-meta">
        <p>
          {t("agentRuntime.policy.actor")}: <strong>{policy.actor}</strong>
        </p>
        <p>
          {t("agentRuntime.policy.reason")}: <strong>{policy.reason}</strong>
        </p>
        <p>
          {t("agentRuntime.policy.createdAt")}:{" "}
          {formatTimestamp(policy.createdAt, locale)}
        </p>
      </div>
      <details className="agent-runtime-details">
        <summary>{t("agentRuntime.policy.sourceManifest")}</summary>
        <dl className="agent-runtime-facts">
          {Object.entries(policy.sourceManifest)
            .sort(([left], [right]) => left.localeCompare(right))
            .map(([field, source]) => (
              <div key={field}>
                <dt>
                  <code>{field}</code>
                </dt>
                <dd>
                  <Badge tone="neutral">{source}</Badge>
                </dd>
              </div>
            ))}
        </dl>
      </details>
      <p className="muted">{t("agentRuntime.policy.notCap")}</p>
    </Panel>
  );
}
