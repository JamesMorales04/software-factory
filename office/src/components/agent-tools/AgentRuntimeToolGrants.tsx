import { useCallback, useEffect, useRef, useState } from "react";
import type {
  AgentToolGrant,
  AgentToolOwnerRequestRecord,
  AgentToolRequestRecord,
} from "../../coreApi";
import { CoreApiError, coreApi } from "../../coreApi";
import { useI18n } from "../../i18n";
import { Select } from "../ui/Field";
import { Panel } from "../ui/Surface";
import { ToolGrantList } from "./ToolGrantList";
import { ToolOwnerRequestList } from "./ToolOwnerRequestList";
import { ToolRequestList } from "./ToolRequestList";
import { ownerDecisionOutcome } from "./toolGrantResolution";

function errorText(cause: unknown, t: ReturnType<typeof useI18n>["t"]): string {
  if (cause instanceof CoreApiError) {
    if (cause.code === "OWNER_DEVICE_SESSION_REQUIRED") {
      return t("toolGrants.error.ownerSessionRequired");
    }
    if (cause.status === 403) {
      return cause.code
        ? t("toolGrants.error.forbiddenCode", { code: cause.code })
        : t("toolGrants.error.forbidden");
    }
    if (cause.status === 401) return t("toolGrants.error.unauthorized");
    return t("toolGrants.error.typed", {
      status: cause.status,
      code: cause.code ?? "—",
      message: cause.message,
    });
  }
  if (cause instanceof Error && cause.message !== "") return cause.message;
  return t("toolGrants.error.unknown");
}

export function AgentRuntimeToolGrants({ campaignId }: { campaignId: string }) {
  const { t } = useI18n();
  const [grants, setGrants] = useState<AgentToolGrant[]>([]);
  const [requests, setRequests] = useState<AgentToolRequestRecord[]>([]);
  const [ownerRequests, setOwnerRequests] = useState<
    AgentToolOwnerRequestRecord[]
  >([]);
  const [stateFilter, setStateFilter] = useState("ALL");
  const [loading, setLoading] = useState(true);
  const [grantsError, setGrantsError] = useState<string | null>(null);
  const [requestsError, setRequestsError] = useState<string | null>(null);
  const [ownerError, setOwnerError] = useState<string | null>(null);
  const [busy, setBusy] = useState<"grant" | "owner" | null>(null);
  const [grantNotice, setGrantNotice] = useState<string | null>(null);
  const [ownerNotice, setOwnerNotice] = useState<string | null>(null);
  const mounted = useRef(true);
  const requestId = useRef(0);

  const load = useCallback(async () => {
    const current = requestId.current + 1;
    requestId.current = current;
    setLoading(true);
    const [grantsResult, requestsResult, ownerResult] =
      await Promise.allSettled([
        coreApi.listToolGrants({ campaignId }),
        coreApi.listToolRequests(campaignId),
        coreApi.listToolOwnerRequests(),
      ]);
    if (!mounted.current || requestId.current !== current) return;
    if (grantsResult.status === "fulfilled") {
      setGrants(grantsResult.value.grants);
      setGrantsError(null);
    } else {
      setGrantsError(errorText(grantsResult.reason, t));
    }
    if (requestsResult.status === "fulfilled") {
      setRequests(requestsResult.value.requests);
      setRequestsError(null);
    } else {
      setRequestsError(errorText(requestsResult.reason, t));
    }
    if (ownerResult.status === "fulfilled") {
      setOwnerRequests(
        ownerResult.value.requests.filter(
          (request) => request.campaignId === campaignId,
        ),
      );
      setOwnerError(null);
    } else {
      setOwnerError(errorText(ownerResult.reason, t));
    }
    setLoading(false);
  }, [campaignId, t]);

  useEffect(() => {
    mounted.current = true;
    setGrants([]);
    setRequests([]);
    setOwnerRequests([]);
    setGrantsError(null);
    setRequestsError(null);
    setOwnerError(null);
    setGrantNotice(null);
    setOwnerNotice(null);
    setStateFilter("ALL");
    void load();
    return () => {
      mounted.current = false;
      requestId.current += 1;
    };
  }, [load]);

  async function revokeGrant(grantId: string, reason: string) {
    setBusy("grant");
    setGrantNotice(null);
    try {
      await coreApi.revokeToolGrant(grantId, reason);
      setGrantNotice(t("toolGrants.grants.revoked"));
      await load();
      return true;
    } catch (cause) {
      const message = errorText(cause, t);
      await load();
      if (mounted.current) setGrantsError(message);
      return false;
    } finally {
      setBusy(null);
    }
  }

  async function decideOwnerRequest(
    ownerRequestId: string,
    approve: boolean,
    reason: string,
  ) {
    setBusy("owner");
    setOwnerNotice(null);
    try {
      const resolution = await coreApi.decideToolOwnerRequest(
        ownerRequestId,
        approve,
        reason,
      );
      if (!mounted.current) return false;
      if (resolution.ownerRequest) {
        const decided = resolution.ownerRequest;
        setOwnerRequests((current) =>
          current.map((request) =>
            request.ownerRequestId === decided.ownerRequestId
              ? decided
              : request,
          ),
        );
      }
      setRequests((current) =>
        current.map((request) =>
          request.requestId === resolution.request.requestId
            ? resolution.request
            : request,
        ),
      );
      const outcome = ownerDecisionOutcome(resolution);
      setOwnerNotice(t(outcome.noticeKey));
      await load();
      return true;
    } catch (cause) {
      const message = errorText(cause, t);
      await load();
      if (mounted.current) setOwnerError(message);
      return false;
    } finally {
      setBusy(null);
    }
  }

  const visibleGrants =
    stateFilter === "ALL"
      ? grants
      : grants.filter((grant) => grant.state === stateFilter);

  return (
    <div className="tool-grants-runtime">
      <Panel data-testid="campaign-tool-grants">
        <div className="tool-grants-section-head">
          <div>
            <h2>{t("toolGrants.runtime.grantsTitle")}</h2>
            <p className="muted">{t("toolGrants.runtime.grantsDescription")}</p>
          </div>
          <Select
            label={t("toolGrants.runtime.stateFilter")}
            value={stateFilter}
            onChange={(event) => setStateFilter(event.target.value)}
          >
            <option value="ALL">{t("toolGrants.filters.allStates")}</option>
            <option value="ACTIVE">{t("toolGrants.grantState.ACTIVE")}</option>
            <option value="CONSUMED">
              {t("toolGrants.grantState.CONSUMED")}
            </option>
            <option value="EXPIRED">
              {t("toolGrants.grantState.EXPIRED")}
            </option>
            <option value="REVOKED">
              {t("toolGrants.grantState.REVOKED")}
            </option>
          </Select>
        </div>
        <p className="ui-callout ui-callout--info">
          {t("toolGrants.runtime.grantAuthorityNote")}
        </p>
        <ToolGrantList
          grants={visibleGrants}
          loading={loading}
          error={grantsError}
          busy={busy === "grant"}
          notice={grantNotice}
          onRevoke={revokeGrant}
          emptyMessage={t("toolGrants.runtime.grantsEmpty")}
        />
      </Panel>

      <Panel data-testid="campaign-tool-requests">
        <h2>{t("toolGrants.runtime.requestsTitle")}</h2>
        <p className="muted">{t("toolGrants.runtime.requestsDescription")}</p>
        <ToolRequestList
          requests={requests}
          loading={loading}
          error={requestsError}
          emptyMessage={t("toolGrants.runtime.requestsEmpty")}
        />
      </Panel>

      <Panel data-testid="campaign-owner-requests">
        <h2>{t("toolGrants.runtime.ownerTitle")}</h2>
        <p className="muted">{t("toolGrants.runtime.ownerDescription")}</p>
        <p className="ui-callout ui-callout--attention">
          {t("toolGrants.runtime.ownerAuthorityNote")}
        </p>
        <ToolOwnerRequestList
          requests={ownerRequests}
          loading={loading}
          error={ownerError}
          busy={busy === "owner"}
          notice={ownerNotice}
          onDecide={decideOwnerRequest}
          emptyMessage={t("toolGrants.runtime.ownerEmpty")}
        />
      </Panel>
    </div>
  );
}
