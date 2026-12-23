import { Badge } from "../components/ui/Badge";
import { EmptyState, Panel } from "../components/ui/Surface";
import type {
  AgenticSpecification,
  FrozenLeadPlanRecord,
  LeadPlanProposalView,
  LeadWorkUnitView,
} from "../coreApi";
import { shortId } from "../format";
import { useI18n } from "../i18n";

export function RequestPlan({
  proposal,
  plan,
  specifications,
  participantState,
}: {
  proposal: LeadPlanProposalView | null;
  plan: FrozenLeadPlanRecord | null;
  specifications: AgenticSpecification[];
  participantState?: string;
}) {
  const { t, formatDate } = useI18n();

  function valuesText(values: string[]): string {
    return values.length === 0
      ? t("request.values.noneRecorded")
      : values.join("; ");
  }

  function checksSummary(unit: LeadWorkUnitView): string {
    return t("request.plan.checksValue", {
      acceptance: unit.acceptanceCriteria.length,
      negative: unit.negativeCases.length,
    });
  }

  function qualityProfileText(
    profile: LeadPlanProposalView["qualityProfile"],
  ): string {
    const kinds =
      profile.requiredKinds.length > 0
        ? profile.requiredKinds.join(", ")
        : t("request.values.noneRecorded");
    const tags =
      profile.requiredTags.length > 0
        ? profile.requiredTags.join(", ")
        : t("request.values.noneRecorded");
    return t("request.plan.qualityProfileValue", { kinds, tags });
  }

  const leadUnits = proposal?.workUnits ?? [];
  // The validated WorkGraph is authoritative on the current path; Lead units
  // are only a display fallback for legacy frozen proposals.
  const hasGraphUnits = specifications.length > 0;
  const hasLeadUnits = !hasGraphUnits && leadUnits.length > 0;
  const unitCount = hasGraphUnits ? specifications.length : leadUnits.length;
  const plannerPending =
    proposal !== null && unitCount === 0 && participantState !== "NOT_REQUIRED";

  return (
    <Panel className="request-panel" as="section">
      <div className="section-heading">
        <h2>{t("request.plan.title")}</h2>
        {plan ? (
          <Badge tone="success">{t("request.plan.frozen")}</Badge>
        ) : proposal ? (
          <Badge tone="attention">{t("request.plan.notFrozen")}</Badge>
        ) : (
          <span className="muted">{t("request.plan.none")}</span>
        )}
      </div>

      {plan ? (
        <div className="request-frozen-plan">
          <p className="muted">{t("request.plan.description")}</p>
          <dl className="request-facts">
            <div>
              <dt>{t("request.plan.planHash")}</dt>
              <dd>
                <code title={plan.plan_hash}>{plan.plan_hash}</code>
              </dd>
            </div>
            <div>
              <dt>{t("request.plan.frozenAt")}</dt>
              <dd>{formatDate(plan.created_at)}</dd>
            </div>
          </dl>
          <details className="request-technical-identity">
            <summary>{t("request.plan.technical")}</summary>
            <dl className="request-facts">
              <div>
                <dt>{t("request.plan.configHash")}</dt>
                <dd>
                  <code title={plan.config_hash}>{plan.config_hash}</code>
                </dd>
              </div>
              <div>
                <dt>{t("request.plan.delegationHash")}</dt>
                <dd>
                  <code title={plan.delegation_hash}>
                    {plan.delegation_hash}
                  </code>
                </dd>
              </div>
              <div>
                <dt>{t("request.plan.proposal")}</dt>
                <dd>
                  <code>{shortId(plan.proposal_id)}</code>
                </dd>
              </div>
            </dl>
          </details>
        </div>
      ) : proposal ? (
        <p className="ui-callout ui-callout--attention">
          {t("request.plan.notFrozenDescription")}
        </p>
      ) : (
        <EmptyState
          title={t("request.plan.emptyTitle")}
          description={t("request.plan.emptyDescription")}
        />
      )}

      {proposal && (
        <div className="request-proposal">
          <div className="section-heading request-proposal-heading">
            <h3>
              {plan
                ? t("request.plan.frozenContent")
                : t("request.plan.proposedPlan")}
            </h3>
            <span className="muted">
              {unitCount > 0
                ? t(
                    unitCount === 1
                      ? "request.plan.workUnitOne"
                      : "request.plan.workUnitOther",
                    { count: unitCount },
                  )
                : t("request.plan.workGraphNotPlanned")}
            </span>
          </div>
          <dl className="request-facts">
            <div>
              <dt>{t("request.plan.objective")}</dt>
              <dd>{proposal.objective}</dd>
            </div>
            <div>
              <dt>{t("request.plan.classRisk")}</dt>
              <dd>
                {proposal.class} / {proposal.riskClass}
              </dd>
            </div>
            <div>
              <dt>{t("request.plan.qualityProfile")}</dt>
              <dd>{qualityProfileText(proposal.qualityProfile)}</dd>
            </div>
            <div>
              <dt>{t("request.plan.route")}</dt>
              <dd>
                <code>
                  {proposal.route.provider}/{proposal.route.model}
                </code>{" "}
                ({proposal.route.mode})
              </dd>
            </div>
            <div>
              <dt>{t("request.plan.checks")}</dt>
              <dd>
                {t("request.plan.checksValue", {
                  acceptance: proposal.acceptanceCriteria.length,
                  negative: proposal.negativeCases.length,
                })}
              </dd>
            </div>
          </dl>
          <dl className="request-facts request-facts--wide">
            <div>
              <dt>{t("request.plan.assumptions")}</dt>
              <dd>{valuesText(proposal.assumptions)}</dd>
            </div>
            <div>
              <dt>{t("request.plan.risks")}</dt>
              <dd>{valuesText(proposal.risks)}</dd>
            </div>
          </dl>

          <h4 className="request-workunits-heading">
            {hasGraphUnits
              ? t("request.plan.workGraphUnits")
              : t("request.plan.workUnits")}
          </h4>
          {plannerPending ? (
            <div className="ui-callout ui-callout--attention" role="status">
              <p>
                <strong>{t("request.plan.plannerPendingTitle")}</strong>{" "}
                {t("request.plan.plannerPendingDescription")}
              </p>
              <p className="muted">
                <code>
                  {participantState || t("request.plan.workGraphNotPlanned")}
                </code>
              </p>
            </div>
          ) : hasGraphUnits ? (
            <ol className="request-workunits">
              {specifications.map((unit) => (
                <li key={unit.id}>
                  <div className="request-workunit-head">
                    <code>{unit.id}</code>
                    <span className="muted">{unit.kind}</span>
                  </div>
                  <p>{unit.description}</p>
                  <dl className="request-workunit-facts">
                    <div>
                      <dt>{t("request.plan.dependsOn")}</dt>
                      <dd>{valuesText(unit.dependsOn)}</dd>
                    </div>
                    <div>
                      <dt>{t("request.plan.allowedPaths")}</dt>
                      <dd>{valuesText(unit.allowedPaths)}</dd>
                    </div>
                    <div>
                      <dt>{t("request.plan.capabilities")}</dt>
                      <dd>{valuesText(unit.capabilities)}</dd>
                    </div>
                    <div>
                      <dt>{t("request.plan.unitStatus")}</dt>
                      <dd>
                        <code>{unit.status}</code>
                      </dd>
                    </div>
                  </dl>
                </li>
              ))}
            </ol>
          ) : hasLeadUnits ? (
            <ol className="request-workunits">
              {leadUnits.map((unit) => (
                <li key={unit.id}>
                  <div className="request-workunit-head">
                    <code>{unit.id}</code>
                    <span className="muted">{unit.kind}</span>
                  </div>
                  <p>{unit.description}</p>
                  <dl className="request-workunit-facts">
                    <div>
                      <dt>{t("request.plan.dependsOn")}</dt>
                      <dd>{valuesText(unit.dependsOn)}</dd>
                    </div>
                    <div>
                      <dt>{t("request.plan.allowedPaths")}</dt>
                      <dd>{valuesText(unit.allowedPaths)}</dd>
                    </div>
                    <div>
                      <dt>{t("request.plan.capabilities")}</dt>
                      <dd>{valuesText(unit.capabilities)}</dd>
                    </div>
                    <div>
                      <dt>{t("request.plan.checks")}</dt>
                      <dd>{checksSummary(unit)}</dd>
                    </div>
                  </dl>
                </li>
              ))}
            </ol>
          ) : (
            <p className="muted">{t("request.plan.noWorkUnits")}</p>
          )}
        </div>
      )}
    </Panel>
  );
}
