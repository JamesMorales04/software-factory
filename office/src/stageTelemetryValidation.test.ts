import { describe, expect, it } from "vitest";
import { isRfc3339Timestamp } from "./stageTelemetryValidation";

describe("isRfc3339Timestamp", () => {
  it.each([
    "2026-11-24T10:00:00Z",
    "2026-11-24T10:00:00.123Z",
    "2026-11-24T10:00:00+02:00",
    "2026-11-24T10:00:00-05:30",
    "2024-02-29T10:00:00Z",
  ])("accepts %s", (value) => {
    expect(isRfc3339Timestamp(value)).toBe(true);
  });

  it.each([
    "2026-11-24",
    "2026-11-24T10:00:00",
    "2025-02-29T10:00:00Z",
    "2026-04-31T10:00:00Z",
    "2026-13-01T10:00:00Z",
    "2026-11-24T24:00:00Z",
    "2026-11-24T10:60:00Z",
    "2026-11-24T10:00:00+24:00",
    "2026-11-24T10:00:00+02:60",
    "not-a-timestamp",
  ])("rejects %s", (value) => {
    expect(isRfc3339Timestamp(value)).toBe(false);
  });

  it("rejects leap second :60 as an unsupported RFC3339 subset", () => {
    expect(isRfc3339Timestamp("2026-11-24T10:00:60Z")).toBe(false);
  });
});
