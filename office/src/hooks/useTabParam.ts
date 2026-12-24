import { useCallback } from "react";
import { useSearchParams } from "react-router-dom";

/** Resolve a query-backed tab and update it without dropping other params. */
export function useTabParam<T extends string>(
  ids: readonly T[],
  fallback: T,
): [T, (next: string) => void] {
  const [searchParams, setSearchParams] = useSearchParams();
  const raw = searchParams.get("tab");
  const tab = ids.includes(raw as T) ? (raw as T) : fallback;
  const setTab = useCallback(
    (next: string) => {
      setSearchParams((current) => {
        const params = new URLSearchParams(current);
        params.set("tab", ids.includes(next as T) ? next : fallback);
        return params;
      });
    },
    [fallback, ids, setSearchParams],
  );
  return [tab, setTab];
}
