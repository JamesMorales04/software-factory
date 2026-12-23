import { beforeEach, describe, expect, it, vi } from "vitest";
import {
  initializeOffice,
  LEGACY_OPERATOR_TOKEN_KEY,
} from "./legacyCredentials";

const LEGACY_TOKEN = "legacy-permanent-operator-token-value";

describe("Office legacy credential cleanup", () => {
  beforeEach(() => {
    vi.restoreAllMocks();
    sessionStorage.clear();
  });

  it("removes a pre-session operator token without reading or transmitting it", () => {
    sessionStorage.setItem(LEGACY_OPERATOR_TOKEN_KEY, LEGACY_TOKEN);
    sessionStorage.setItem("unrelated-office-key", "keep-me");
    const fetchMock = vi.spyOn(globalThis, "fetch");

    initializeOffice();

    expect(sessionStorage.getItem(LEGACY_OPERATOR_TOKEN_KEY)).toBeNull();
    expect(sessionStorage.getItem("unrelated-office-key")).toBe("keep-me");
    expect(fetchMock).not.toHaveBeenCalled();
  });

  it("does not fail Office startup when session storage is unavailable", () => {
    const removeItem = vi
      .spyOn(Storage.prototype, "removeItem")
      .mockImplementation(() => {
        throw new Error("storage disabled");
      });

    expect(() => initializeOffice()).not.toThrow();
    removeItem.mockRestore();
  });
});
