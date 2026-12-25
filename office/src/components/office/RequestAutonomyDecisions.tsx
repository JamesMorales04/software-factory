import { useState } from "react";
import {
  type AutonomyExceptionRecord,
  CoreApiError,
  coreApi,
} from "../../coreApi";
import { useI18n } from "../../i18n";
import { PendingAutonomyExceptions } from "./AutonomyExceptions";

/**
 * Request-bound Owner decisions for pending autonomy exceptions. The same
 * exact-digest one-way decision contract as the Decision Inbox is used, but the
 * action lives beside the request callout that surfaced the blocker.
 */
export function RequestAutonomyDecisions({
  exceptions,
  onChanged,
}: {
  exceptions: AutonomyExceptionRecord[];
  onChanged?: () => void;
}) {
  const { t } = useI18n();
  const pending = exceptions.filter(
    (exception) => exception.status === "PENDING",
  );
  const [reasons, setReasons] = useState<Record<string, string>>({});
  const [reasonErrors, setReasonErrors] = useState<
    Record<string, string | undefined>
  >({});
  const [notices, setNotices] = useState<Record<string, string>>({});
  const [busyId, setBusyId] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  if (pending.length === 0) return null;

  async function decide(
    exception: AutonomyExceptionRecord,
    decision: "APPROVE" | "DENY",
  ) {
    const reason = (reasons[exception.id] ?? "").trim();
    if (reason === "") {
      setReasonErrors((current) => ({
        ...current,
        [exception.id]: t("autonomy.inbox.reasonRequired"),
      }));
      return;
    }
    setReasonErrors((current) => ({
      ...current,
      [exception.id]: undefined,
    }));
    setBusyId(exception.id);
    setError(null);
    try {
      await coreApi.decideAutonomyException(exception.id, {
        expectedDigest: exception.draftDigest,
        decision,
        reason,
      });
      setNotices((current) => ({
        ...current,
        [exception.id]:
          decision === "APPROVE"
            ? t("autonomy.inbox.approved")
            : t("autonomy.inbox.denied"),
      }));
      setReasons((current) => {
        const next = { ...current };
        delete next[exception.id];
        return next;
      });
      onChanged?.();
    } catch (cause) {
      const stale =
        cause instanceof CoreApiError &&
        [
          "AUTONOMY_EXCEPTION_EXPIRED",
          "AUTONOMY_EXCEPTION_ALREADY_DECIDED",
          "AUTONOMY_EXCEPTION_DIGEST_MISMATCH",
        ].includes(cause.code ?? "");
      if (stale) {
        onChanged?.();
        setError(t("autonomy.inbox.stale"));
      } else if (cause instanceof CoreApiError) {
        setError(cause.message);
      } else {
        setError(t("autonomy.inbox.error"));
      }
    } finally {
      setBusyId(null);
    }
  }

  return (
    <PendingAutonomyExceptions
      exceptions={pending}
      loading={false}
      error={error}
      busyId={busyId}
      notices={notices}
      reasons={reasons}
      reasonErrors={reasonErrors}
      onReasonChange={(id, value) => {
        setReasons((current) => ({ ...current, [id]: value }));
        setReasonErrors((current) => ({ ...current, [id]: undefined }));
      }}
      onDecide={(exception, decision) => void decide(exception, decision)}
      onRetry={() => setError(null)}
    />
  );
}
