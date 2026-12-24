/**
 * Safe Web Storage access with an in-memory fallback.
 *
 * Browsers can deny localStorage/sessionStorage outright (private modes,
 * sandboxed frames, quota or policy errors). Office preferences are local UI
 * state, so a denied store must never crash rendering or lose the choice for
 * the current page session.
 */
type StorageKind = "local" | "session";

const memory: Record<StorageKind, Map<string, string>> = {
  local: new Map(),
  session: new Map(),
};

function storageFor(kind: StorageKind): Storage | null {
  if (typeof window === "undefined") return null;
  try {
    return kind === "local" ? window.localStorage : window.sessionStorage;
  } catch {
    return null;
  }
}

export function safeStorageGetItem(
  key: string,
  kind: StorageKind = "local",
): string | null {
  const fallback = memory[kind];
  try {
    const storage = storageFor(kind);
    if (storage) {
      const value = storage.getItem(key);
      if (value !== null) {
        fallback.set(key, value);
        return value;
      }
    }
  } catch {
    // Fall through to the in-memory value.
  }
  return fallback.get(key) ?? null;
}

export function safeStorageSetItem(
  key: string,
  value: string,
  kind: StorageKind = "local",
): void {
  memory[kind].set(key, value);
  try {
    storageFor(kind)?.setItem(key, value);
  } catch {
    // The in-memory fallback keeps the current page session consistent.
  }
}
