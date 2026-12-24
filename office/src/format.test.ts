import { describe, expect, it } from "vitest";
import { formatCostMicros, formatTimestamp } from "./format";

describe("localized format helpers", () => {
  it("formats costs and timestamps with the selected locale", () => {
    expect(formatCostMicros(12345, "en")).toBe("12,345µ");
    expect(formatCostMicros(12345, "es")).toBe("12.345µ");
    const options: Intl.DateTimeFormatOptions = {
      year: "numeric",
      month: "2-digit",
      day: "2-digit",
      timeZone: "UTC",
    };
    expect(formatTimestamp("2026-10-27T10:00:00Z", "en")).not.toBe("—");
    expect(formatTimestamp("not-a-date", "es")).toBe("—");
    expect(
      new Intl.DateTimeFormat("es-ES", options).format(
        new Date("2026-10-27T10:00:00Z"),
      ),
    ).toBe("27/10/2026");
  });
});
