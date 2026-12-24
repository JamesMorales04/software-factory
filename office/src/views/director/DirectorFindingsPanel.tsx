import { Badge } from "../../components/ui/Badge";
import { Button } from "../../components/ui/Button";
import { Input, Select, Textarea } from "../../components/ui/Field";
import { Panel } from "../../components/ui/Surface";
import type { AgenticRequestDetail } from "../../coreApi";
import { useI18n } from "../../i18n";

export function DirectorFindingsPanel({
  findings,
  findingId,
  findingEvidence,
  findingOwnerDecision,
  findingBusy,
  findingError,
  findingNotice,
  onFindingIdChange,
  onFindingEvidenceChange,
  onFindingOwnerDecisionChange,
  onResolve,
  onRefute,
}: {
  findings: AgenticRequestDetail["findings"];
  findingId: string;
  findingEvidence: string;
  findingOwnerDecision: string;
  findingBusy: string | null;
  findingError: string | null;
  findingNotice: string | null;
  onFindingIdChange: (value: string) => void;
  onFindingEvidenceChange: (value: string) => void;
  onFindingOwnerDecisionChange: (value: string) => void;
  onResolve: () => void;
  onRefute: () => void;
}) {
  const { t } = useI18n();
  return (
    <Panel>
      <div className="section-heading">
        <h2>{t("director.findings.title")}</h2>
        <Badge
          tone={
            findings.some((finding) => finding.status === "OPEN")
              ? "attention"
              : "success"
          }
        >
          {t("director.findings.open", {
            count: findings.filter((finding) => finding.status === "OPEN")
              .length,
          })}
        </Badge>
      </div>
      {findingError && (
        <p className="ui-callout ui-callout--danger" role="alert">
          {findingError}
        </p>
      )}
      {findingNotice && (
        <p className="notice" role="status">
          {findingNotice}
        </p>
      )}
      {findings.length === 0 ? (
        <p className="muted">{t("director.findings.empty")}</p>
      ) : (
        <ul className="director-findings">
          {findings.map((finding) => (
            <li key={finding.id}>
              <div className="director-finding-head">
                <code>{finding.findingId}</code>
                <Badge
                  tone={finding.status === "OPEN" ? "attention" : "success"}
                >
                  {finding.status}
                </Badge>
                <span className="muted">{finding.route}</span>
              </div>
              <p className="muted">
                {t("director.findings.reviewer", {
                  value: finding.reviewerPrincipal,
                })}
              </p>
              {finding.evidenceRefs.length > 0 && (
                <p className="muted">
                  {t("director.findings.evidence", {
                    value: finding.evidenceRefs.join(", "),
                  })}
                </p>
              )}
            </li>
          ))}
        </ul>
      )}
      {findings.some((finding) => finding.status === "OPEN") && (
        <div className="director-finding-form">
          <Select
            label={t("director.findings.select")}
            value={findingId}
            onChange={(event) => onFindingIdChange(event.target.value)}
            disabled={findingBusy !== null}
          >
            <option value="">{t("director.findings.selectPlaceholder")}</option>
            {findings
              .filter((finding) => finding.status === "OPEN")
              .map((finding) => (
                <option key={finding.id} value={finding.findingId}>
                  {finding.findingId} · {finding.route}
                </option>
              ))}
          </Select>
          <Textarea
            label={t("director.findings.evidenceLabel")}
            value={findingEvidence}
            onChange={(event) => onFindingEvidenceChange(event.target.value)}
            disabled={findingBusy !== null}
          />
          <Input
            label={t("director.findings.ownerDecision")}
            help={t("director.findings.ownerDecisionHelp")}
            value={findingOwnerDecision}
            onChange={(event) =>
              onFindingOwnerDecisionChange(event.target.value)
            }
            disabled={findingBusy !== null}
          />
          <div className="director-priority">
            <Button
              size="sm"
              busy={findingBusy === "RESOLVED"}
              disabled={findingBusy !== null || findingId === ""}
              onClick={() => onResolve()}
            >
              {t("director.findings.resolve")}
            </Button>
            <Button
              variant="danger"
              size="sm"
              busy={findingBusy === "REFUTED"}
              disabled={
                findingBusy !== null ||
                findingId === "" ||
                findingOwnerDecision.trim() === ""
              }
              onClick={() => onRefute()}
            >
              {t("director.findings.refute")}
            </Button>
          </div>
        </div>
      )}
    </Panel>
  );
}
