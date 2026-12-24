import { describe, expect, it } from "vitest";
import { en } from "./catalog.en";
import {
  dynamicPrefixesUsedInSources,
  unreferencedCatalogKeys,
} from "./catalogUsage";
import { DYNAMIC_MESSAGE_KEY_PREFIXES } from "./dynamicKeys";

const rawSources = import.meta.glob(
  ["../**/*.{ts,tsx}", "!../**/*.test.{ts,tsx}"],
  {
    query: "?raw",
    import: "default",
    eager: true,
  },
) as Record<string, string>;

describe("catalog usage gate", () => {
  it("has no unreferenced catalog keys", () => {
    const unused = unreferencedCatalogKeys(Object.keys(en), rawSources);
    expect(unused).toEqual([]);
  });

  it("keeps every dynamic key prefix backed by source code and catalog entries", () => {
    expect(dynamicPrefixesUsedInSources(rawSources)).toEqual([
      ...DYNAMIC_MESSAGE_KEY_PREFIXES,
    ]);
    for (const prefix of DYNAMIC_MESSAGE_KEY_PREFIXES) {
      expect(
        Object.keys(en).some((key) => key.startsWith(prefix)),
        `dynamic prefix ${prefix}`,
      ).toBe(true);
    }
  });
});
