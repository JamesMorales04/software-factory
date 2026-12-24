import type {
  Candidate,
  CandidateFinalSource,
  Gate,
  QualityReceipt,
  QualityRole,
  ReviewFinding,
} from "../../coreApi";
import { formatCostMicros, formatTimestamp, shortId } from "../../format";
import { useI18n } from "../../i18n";
import { Badge } from "../ui/Badge";
import { StatusBadge } from "./StatusBadge";

export function ReceiptEvidenceTable({
  receipts,
}: {
  receipts: QualityReceipt[];
}) {
  const { t, locale } = useI18n();
  const roles: QualityRole[] = ["verifier", "reviewer"];
  return (
    <div className="table-responsive">
      <table data-testid="candidate-receipts">
        <thead>
          <tr>
            <th>{t("evidence.receipts.role")}</th>
            <th>{t("evidence.receipts.result")}</th>
            <th>{t("evidence.receipts.evidence")}</th>
            <th>{t("evidence.receipts.principal")}</th>
            <th>{t("evidence.receipts.received")}</th>
          </tr>
        </thead>
        <tbody>
          {roles.map((role) => {
            const receipt = receipts.find((item) => item.role === role);
            if (!receipt) {
              return (
                <tr key={role}>
                  <th scope="row">{role}</th>
                  <td data-label={t("evidence.receipts.result")}>
                    <StatusBadge status="PENDING" />
                  </td>
                  <td
                    className="muted"
                    data-label={t("evidence.receipts.evidence")}
                  >
                    {t("evidence.receipts.noReceipt")}
                  </td>
                  <td
                    className="muted"
                    data-label={t("evidence.receipts.principal")}
                  >
                    —
                  </td>
                  <td
                    className="muted"
                    data-label={t("evidence.receipts.received")}
                  >
                    —
                  </td>
                </tr>
              );
            }
            return (
              <tr key={role}>
                <th scope="row">{role}</th>
                <td data-label={t("evidence.receipts.result")}>
                  <StatusBadge status={receipt.result} />
                </td>
                <td data-label={t("evidence.receipts.evidence")}>
                  <StatusBadge status={receipt.evidence} />
                </td>
                <td data-label={t("evidence.receipts.principal")}>
                  <code>{receipt.principal_id}</code>
                </td>
                <td
                  className="muted"
                  data-label={t("evidence.receipts.received")}
                >
                  {formatTimestamp(receipt.received_at, locale)}
                  <div>
                    {t("evidence.receipts.receipt", {
                      id: shortId(receipt.receipt_id),
                    })}
                  </div>
                </td>
              </tr>
            );
          })}
        </tbody>
      </table>
    </div>
  );
}

export function ReceiptModelProvenance({
  receipts,
}: {
  receipts: QualityReceipt[];
}) {
  const { t, locale, formatNumber } = useI18n();
  const modelReceipts = receipts.filter(
    (receipt) => receipt.mechanism !== "DETERMINISTIC",
  );
  if (modelReceipts.length === 0) return null;
  return (
    <div data-testid="receipt-model-provenance">
      {modelReceipts.map((receipt) => (
        <p className="muted" key={receipt.receipt_id}>
          {t("evidence.provenance", {
            role: receipt.role,
            provider:
              receipt.model_provider || t("evidence.providerNotRecorded"),
            model: receipt.model_name || t("evidence.modelNotRecorded"),
            reservation: receipt.model_reservation_id
              ? shortId(receipt.model_reservation_id)
              : t("common.notRecorded"),
            request: receipt.model_request_sha256
              ? shortId(receipt.model_request_sha256, 12)
              : t("common.notRecorded"),
            usage: receipt.usage_known
              ? t("evidence.usage", {
                  input: formatNumber(receipt.input_tokens),
                  output: formatNumber(receipt.output_tokens),
                  total: formatNumber(receipt.total_tokens),
                  cost: formatCostMicros(receipt.cost_micros, locale),
                })
              : t("evidence.usageUnmeasured"),
          })}
        </p>
      ))}
    </div>
  );
}

function FindingList({ findings }: { findings: ReviewFinding[] }) {
  const { t } = useI18n();
  if (findings.length === 0) return null;
  return (
    <ul className="findings">
      {findings.map((finding) => (
        <li key={finding.id}>
          <StatusBadge
            status={
              finding.severity === "critical" || finding.severity === "blocking"
                ? "FAIL"
                : finding.severity === "warning"
                  ? "CHANGES_REQUESTED"
                  : "PENDING"
            }
            label={finding.severity}
          />{" "}
          <strong>{finding.category}</strong>: {finding.message}{" "}
          <span className="muted">
            {t("evidence.finding.points", { points: finding.points })}
          </span>
          {finding.rationale.trim() !== "" && (
            <div className="muted">{finding.rationale}</div>
          )}
          {finding.evidenceRefs.length > 0 && (
            <span className="muted"> ({finding.evidenceRefs.join(", ")})</span>
          )}
        </li>
      ))}
    </ul>
  );
}

export function ReviewFindings({ receipts }: { receipts: QualityReceipt[] }) {
  const withFindings = receipts.filter(
    (receipt) => receipt.findings.length > 0,
  );
  const { t } = useI18n();
  if (withFindings.length === 0) {
    return <p className="muted">{t("evidence.noFindings")}</p>;
  }
  return (
    <div data-testid="review-findings">
      {withFindings.map((receipt) => (
        <div key={receipt.receipt_id}>
          <p className="muted">
            {receipt.role} / {receipt.mechanism}
          </p>
          <FindingList findings={receipt.findings} />
        </div>
      ))}
    </div>
  );
}

export function QualityGatePanel({
  gate,
  candidateId,
  finalSource,
}: {
  gate: Gate | null;
  candidateId: string;
  finalSource?: CandidateFinalSource | null;
}) {
  const { t, locale } = useI18n();
  if (!gate) {
    return (
      <div className="ui-callout ui-callout--attention" role="status">
        <strong>PENDING</strong> —{" "}
        {t("evidence.gate.pending", { id: shortId(candidateId) })}
      </div>
    );
  }
  const repairAuthorization =
    gate.outcome === "REPAIR_REQUIRED" || gate.outcome === "HUMAN_REQUIRED"
      ? gate.repair_authorization
      : null;
  const source = gate.final_source ?? finalSource ?? null;
  return (
    <div data-testid="quality-gate">
      <p>
        <StatusBadge status={gate.outcome} />{" "}
        <span className="muted">
          {t("evidence.gate.decided", {
            date: formatTimestamp(gate.decided_at, locale),
          })}
        </span>
      </p>
      {source && (
        <p>
          <span className="muted">{t("evidence.gate.finalSource")} </span>
          <CandidateFinalSourceBadge source={source} />
        </p>
      )}
      {gate.reviewerReceiptIds && gate.reviewerReceiptIds.length > 0 && (
        <p className="muted">
          {t("evidence.gate.reviewers", {
            count: gate.reviewerReceiptIds.length,
          })}
        </p>
      )}
      {gate.reasons.length === 0 ? (
        <p className="muted">{t("evidence.gate.noReasons")}</p>
      ) : (
        <ul className="findings">
          {gate.reasons.map((reason) => (
            <li key={reason}>{reason}</li>
          ))}
        </ul>
      )}
      {repairAuthorization && (
        <div className="ui-callout ui-callout--attention" role="status">
          <strong>{t("evidence.repair.title")}</strong>{" "}
          <StatusBadge status={repairAuthorization.decision} />{" "}
          <span className="muted">
            {t("evidence.repair.detail", {
              points: repairAuthorization.total_points,
              cycle: repairAuthorization.cycle_index,
              reason: repairAuthorization.reason,
            })}
          </span>
        </div>
      )}
    </div>
  );
}

export function CandidateFinalSourceBadge({
  source,
}: {
  source: CandidateFinalSource;
}) {
  const { t } = useI18n();
  const salvage = source === "STAGNATION_SALVAGE";
  return (
    <span
      className="candidate-final-source"
      data-testid="candidate-final-source"
      data-final-source={source}
    >
      <Badge tone={salvage ? "attention" : "neutral"}>
        {t(
          salvage
            ? "evidence.finalSource.salvage"
            : "evidence.finalSource.model",
        )}
      </Badge>{" "}
      <span className="muted">
        {t(
          salvage
            ? "evidence.finalSource.salvageDetail"
            : "evidence.finalSource.modelDetail",
        )}
      </span>
    </span>
  );
}

export function CandidateIdentity({ candidate }: { candidate: Candidate }) {
  const { t, locale } = useI18n();
  return (
    <dl className="detail">
      <dt>{t("evidence.identity.commit")}</dt>
      <dd>
        <code title={candidate.commit_sha}>
          {shortId(candidate.commit_sha, 12)}
        </code>
      </dd>
      <dt>{t("evidence.identity.tree")}</dt>
      <dd>
        <code title={candidate.tree_sha}>
          {shortId(candidate.tree_sha, 12)}
        </code>
      </dd>
      <dt>{t("evidence.identity.attempt")}</dt>
      <dd>
        <code>{shortId(candidate.attempt_id)}</code>
      </dd>
      <dt>{t("evidence.identity.implementer")}</dt>
      <dd>
        <code>{candidate.implementer_id}</code>
      </dd>
      <dt>{t("evidence.identity.finalSource")}</dt>
      <dd>
        <CandidateFinalSourceBadge source={candidate.final_source} />
      </dd>
      <dt>{t("evidence.identity.recorded")}</dt>
      <dd>{formatTimestamp(candidate.created_at, locale)}</dd>
    </dl>
  );
}
