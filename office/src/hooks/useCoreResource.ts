import { useCallback, useEffect, useRef, useState } from "react";
import { CoreApiError } from "../coreApi";

export type CoreResourceState<T> =
  | { status: "loading" }
  | { status: "ready"; data: T }
  | { status: "unavailable" }
  | { status: "error"; cause: unknown };

/**
 * Shared single-resource Core read with cancellation-by-generation and retry.
 * The loader is kept in a ref so language switches do not refetch.
 */
export function useCoreResource<T>({
  load,
  resourceKey,
  enabled = true,
  notFoundAsUnavailable = true,
}: {
  load: () => Promise<T>;
  resourceKey: string;
  enabled?: boolean;
  notFoundAsUnavailable?: boolean;
}): { state: CoreResourceState<T>; reload: () => void } {
  const loadRef = useRef(load);
  loadRef.current = load;
  const [state, setState] = useState<CoreResourceState<T>>({
    status: "loading",
  });
  const [reloadToken, setReloadToken] = useState(0);

  useEffect(() => {
    void reloadToken;
    void resourceKey;
    if (!enabled) {
      setState({ status: "loading" });
      return;
    }
    let active = true;
    setState({ status: "loading" });
    void loadRef.current().then(
      (data) => {
        if (active) setState({ status: "ready", data });
      },
      (cause: unknown) => {
        if (!active) return;
        if (
          notFoundAsUnavailable &&
          cause instanceof CoreApiError &&
          cause.status === 404
        ) {
          setState({ status: "unavailable" });
        } else {
          setState({ status: "error", cause });
        }
      },
    );
    return () => {
      active = false;
    };
  }, [enabled, notFoundAsUnavailable, reloadToken, resourceKey]);

  const reload = useCallback(() => setReloadToken((value) => value + 1), []);
  return { state, reload };
}
