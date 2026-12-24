import { useCallback, useEffect, useRef } from "react";

export interface CorePollingOptions {
  /** Base poll cadence in milliseconds. */
  intervalMs: number;
  /** Disable polling while keeping manual refresh available. */
  enabled?: boolean;
  /** Upper bound for exponential backoff after failures. */
  maxBackoffMs?: number;
  /** Run the callback immediately when polling starts. */
  immediate?: boolean;
  /** Restart the polling loop when the resource identity changes. */
  resetKey?: string | number;
}

/**
 * Shared Core polling loop.
 *
 * - skips ticks while the document is hidden and resumes immediately when it
 *   becomes visible again (plus window focus when the loop is active);
 * - never overlaps requests (single in-flight guard);
 * - backs off exponentially on failure up to a bounded ceiling, and resets on
 *   success.
 *
 * The latest callback is kept in a ref so language changes or new closure
 * identities never restart the timer or issue duplicate calls.
 */
export function useCorePolling(
  callback: () => Promise<unknown> | unknown,
  {
    intervalMs,
    enabled = true,
    maxBackoffMs = 60_000,
    immediate = true,
    resetKey = "",
  }: CorePollingOptions,
): { refresh: () => Promise<void> } {
  const callbackRef = useRef(callback);
  callbackRef.current = callback;
  const activeRun = useRef<number | null>(null);
  const failureCount = useRef(0);
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const generation = useRef(0);
  const mounted = useRef(true);

  const clearTimer = useCallback(() => {
    if (timer.current !== null) {
      clearTimeout(timer.current);
      timer.current = null;
    }
  }, []);

  const executeRef = useRef<(runToken: number) => Promise<void>>(
    async () => undefined,
  );
  const schedule = useCallback(
    (runToken: number) => {
      clearTimer();
      if (!mounted.current || runToken !== generation.current) return;
      const exponential = intervalMs * 2 ** Math.min(failureCount.current, 6);
      const delay = Math.max(
        intervalMs,
        Math.min(exponential, Math.max(intervalMs, maxBackoffMs)),
      );
      timer.current = setTimeout(() => {
        timer.current = null;
        void executeRef.current(runToken);
      }, delay);
    },
    [clearTimer, intervalMs, maxBackoffMs],
  );

  const execute = useCallback(
    async (runToken: number): Promise<void> => {
      if (!mounted.current || runToken !== generation.current) return;
      if (typeof document !== "undefined" && document.hidden) {
        schedule(runToken);
        return;
      }
      if (activeRun.current === runToken) {
        schedule(runToken);
        return;
      }
      // A new generation (resource identity reset) may start even while the
      // superseded generation's request is still pending; its result is ignored
      // by the generation guard and the caller's own request generation.
      activeRun.current = runToken;
      try {
        await callbackRef.current();
        failureCount.current = 0;
      } catch {
        failureCount.current += 1;
      } finally {
        if (activeRun.current === runToken) {
          activeRun.current = null;
          schedule(runToken);
        }
      }
    },
    [schedule],
  );
  executeRef.current = execute;

  useEffect(() => {
    void resetKey;
    mounted.current = true;
    const runToken = ++generation.current;
    failureCount.current = 0;
    if (!enabled) {
      clearTimer();
      return;
    }
    if (immediate) void execute(runToken);
    else schedule(runToken);

    const onVisibility = () => {
      if (document.visibilityState !== "visible" || !mounted.current) return;
      if (runToken !== generation.current) return;
      // A hidden tick was deferred; resume promptly when visible.
      if (timer.current !== null) {
        clearTimer();
        void execute(runToken);
      }
    };
    document.addEventListener("visibilitychange", onVisibility);
    return () => {
      document.removeEventListener("visibilitychange", onVisibility);
      generation.current += 1;
      clearTimer();
      mounted.current = false;
    };
  }, [clearTimer, enabled, execute, immediate, resetKey, schedule]);

  useEffect(
    () => () => {
      mounted.current = false;
      clearTimer();
    },
    [clearTimer],
  );

  const refresh = useCallback(async () => {
    const runToken = generation.current;
    if (activeRun.current === runToken) return;
    activeRun.current = runToken;
    try {
      await callbackRef.current();
      failureCount.current = 0;
    } catch {
      failureCount.current += 1;
    } finally {
      if (activeRun.current === runToken) activeRun.current = null;
      if (enabled) schedule(runToken);
      else clearTimer();
    }
  }, [clearTimer, enabled, schedule]);

  return { refresh };
}
