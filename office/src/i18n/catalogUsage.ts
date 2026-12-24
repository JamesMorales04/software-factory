import { DYNAMIC_MESSAGE_KEY_PREFIXES } from "./dynamicKeys";

type GlobbedSources = Record<string, string>;

/**
 * Returns catalog keys that no source file references literally or through a
 * registered dynamic prefix. Used by the catalog usage gate test.
 */
export function unreferencedCatalogKeys(
  keys: readonly string[],
  rawSources: GlobbedSources,
): string[] {
  const productionSources = Object.entries(rawSources)
    .filter(
      ([path]) =>
        !path.includes(".test.") &&
        !/\/catalog\.(en|es)\.ts$/.test(path) &&
        !path.endsWith("/dynamicKeys.ts") &&
        !path.endsWith("/catalogUsage.ts"),
    )
    .map(([, source]) => source)
    .join("\n");
  return keys.filter((key) => {
    if (
      productionSources.includes(`"${key}"`) ||
      productionSources.includes(`'${key}'`)
    ) {
      return false;
    }
    return !DYNAMIC_MESSAGE_KEY_PREFIXES.some((prefix) =>
      key.startsWith(prefix),
    );
  });
}

export function dynamicPrefixesUsedInSources(
  rawSources: GlobbedSources,
): string[] {
  const productionSources = Object.entries(rawSources)
    .filter(
      ([path]) => !path.includes(".test.") && !path.endsWith("/dynamicKeys.ts"),
    )
    .map(([, source]) => source)
    .join("\n");
  return DYNAMIC_MESSAGE_KEY_PREFIXES.filter((prefix) =>
    productionSources.includes(`${prefix}\${`),
  );
}
