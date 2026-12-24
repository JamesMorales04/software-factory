import { afterEach, describe, expect, it, vi } from "vitest";
import { safeStorageGetItem, safeStorageSetItem } from "./storage";

describe("safe storage helper", () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it("keeps the current page-session value when Web Storage throws", () => {
    vi.spyOn(Storage.prototype, "getItem").mockImplementation(() => {
      throw new Error("storage denied");
    });
    vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
      throw new Error("storage denied");
    });
    expect(() => safeStorageSetItem("factory-test-key", "kept")).not.toThrow();
    expect(safeStorageGetItem("factory-test-key")).toBe("kept");
  });
});
