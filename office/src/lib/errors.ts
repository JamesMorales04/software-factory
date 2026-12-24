import { CoreApiError } from "../coreApi";

/** Human-readable message for actions/loads that surface Error.message too. */
export function errorMessage(cause: unknown, fallback: string): string {
  if (cause instanceof CoreApiError) return cause.message;
  if (cause instanceof Error && cause.message !== "") return cause.message;
  return fallback;
}

/** Typed Core error text; unknown failures use the caller's localized fallback. */
export function errorText(cause: unknown, fallback: string): string {
  return cause instanceof CoreApiError ? cause.message : fallback;
}

export function isNotFound(cause: unknown): boolean {
  return cause instanceof CoreApiError && cause.status === 404;
}

/**
 * Typed stale-revision conflict. Core emits a stable code for newer routes;
 * the legacy update endpoint only exposes HTTP 409 without a code today, so a
 * codeless 409 remains a conflict (never a message substring check).
 */
export function isStaleConflict(
  cause: unknown,
  expectedCode?: string,
): boolean {
  if (!(cause instanceof CoreApiError)) return false;
  if (expectedCode && cause.code === expectedCode) return true;
  return (
    cause.status === 409 && (cause.code === null || cause.code === undefined)
  );
}

export function isSubscriptionProvider(provider: string): boolean {
  return provider === "opencode-go" || provider === "codex";
}

export function subscriptionProviderLabel(provider: string): string {
  if (provider === "opencode-go") return "OpenCode Go";
  if (provider === "codex") return "Codex";
  return provider;
}
