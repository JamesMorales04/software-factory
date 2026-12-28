/// <reference types="node" />
// @vitest-environment node
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { describe, expect, it } from "vitest";

const repoRoot = resolve(import.meta.dirname, "../../..");
const read = (path: string) => readFileSync(resolve(repoRoot, path), "utf8");

function camelCase(field: string): string {
  return field.replace(/_([a-z0-9])/g, (_, letter: string) =>
    letter.toUpperCase(),
  );
}

function screamingSnake(name: string): string {
  return name
    .replace(/([a-z0-9])([A-Z])/g, "$1_$2")
    .replace(/([A-Z]+)([A-Z][a-z])/g, "$1_$2")
    .toUpperCase();
}

function matchingBlock(source: string, openIndex: number): string {
  const open = source[openIndex];
  const close = open === "{" ? "}" : open === "(" ? ")" : "]";
  let depth = 0;
  let inString = false;
  for (let i = openIndex; i < source.length; i += 1) {
    const char = source[i];
    if (inString) {
      if (char === "\\") i += 1;
      else if (char === '"') inString = false;
      continue;
    }
    if (char === '"') {
      inString = true;
      continue;
    }
    if (char === open) depth += 1;
    else if (char === close) {
      depth -= 1;
      if (depth === 0) return source.slice(openIndex, i + 1);
    }
  }
  throw new Error(`unbalanced ${open} block`);
}

function rustStructFields(
  source: string,
  structName: string,
  renameAll: "camelCase" | "none",
): string[] {
  const match = new RegExp(`(?:pub )?struct ${structName} \\{`).exec(source);
  if (!match || match.index === undefined) {
    throw new Error(`missing Rust struct ${structName}`);
  }
  const body = matchingBlock(source, source.indexOf("{", match.index));
  return [...body.matchAll(/^\s*(?:pub\s+)?([a-z0-9_]+)\s*:/gm)].map((field) =>
    renameAll === "camelCase" ? camelCase(field[1]) : field[1],
  );
}

function rustEnumVariants(
  source: string,
  enumName: string,
  renameAll: "SCREAMING_SNAKE_CASE" | "none",
): string[] {
  const match = new RegExp(`pub enum ${enumName} \\{`).exec(source);
  if (!match || match.index === undefined) {
    throw new Error(`missing Rust enum ${enumName}`);
  }
  const body = matchingBlock(source, source.indexOf("{", match.index));
  return [...body.matchAll(/^\s*([A-Z][A-Za-z0-9]*),/gm)].map((variant) =>
    renameAll === "SCREAMING_SNAKE_CASE"
      ? screamingSnake(variant[1])
      : variant[1],
  );
}

function tsTypeFields(source: string, typeName: string): string[] {
  const match = new RegExp(
    `export (?:interface|type) ${typeName}\\b[^{=]*[={]`,
  ).exec(source);
  if (!match || match.index === undefined) {
    throw new Error(`missing TypeScript type ${typeName}`);
  }
  const openIndex = source.indexOf("{", match.index);
  const body = matchingBlock(source, openIndex);
  return [...body.matchAll(/^\s*([A-Za-z0-9_]+)\??\s*:/gm)].map(
    (field) => field[1],
  );
}

function tsUnionValues(source: string, typeName: string): string[] {
  const match = new RegExp(`export type ${typeName} =([\\s\\S]*?);`).exec(
    source,
  );
  if (!match) throw new Error(`missing TypeScript union ${typeName}`);
  return [...match[1].matchAll(/"([^"]+)"/g)].map((value) => value[1]);
}

function functionBody(source: string, signature: string): string {
  const index = source.indexOf(signature);
  if (index < 0) throw new Error(`missing Rust function ${signature}`);
  const brace = source.indexOf("{", index);
  return matchingBlock(source, brace);
}

function objectKeysFromText(text: string): string[] {
  // Parse keys of one JSON object literal, ignoring nested objects/arrays and
  // string values. The text must start at the object's opening brace.
  const openIndex = text.indexOf("{");
  if (openIndex < 0) throw new Error("missing object literal");
  const keys: string[] = [];
  let depth = 1;
  let i = openIndex + 1;
  while (i < text.length) {
    const char = text[i];
    if (char === '"') {
      let end = i + 1;
      while (end < text.length) {
        if (text[end] === "\\") end += 2;
        else if (text[end] === '"') break;
        else end += 1;
      }
      const value = text.slice(i + 1, end);
      let cursor = end + 1;
      while (/\s/.test(text[cursor] ?? "")) cursor += 1;
      if (depth === 1 && text[cursor] === ":") keys.push(value);
      i = end + 1;
      continue;
    }
    if (char === "{" || char === "[" || char === "(") {
      depth += 1;
    } else if (char === "}" || char === "]" || char === ")") {
      depth -= 1;
      if (depth === 0) break;
    }
    i += 1;
  }
  return keys;
}

function jsonObjectAfter(source: string, marker: string): string {
  const index = source.indexOf(marker);
  if (index < 0) throw new Error(`missing marker ${marker}`);
  const objectStart = source.indexOf("{", index + marker.length);
  if (objectStart < 0) throw new Error(`missing json object after ${marker}`);
  return matchingBlock(source, objectStart);
}

function jsonObjectContaining(source: string, marker: string): string {
  const index = source.indexOf(marker);
  if (index < 0) throw new Error(`missing marker ${marker}`);
  const objectStart = source.lastIndexOf("{", index);
  if (objectStart < 0) throw new Error(`missing json object around ${marker}`);
  return matchingBlock(source, objectStart);
}

const sorted = (values: string[]) => [...values].sort();
const expectSameFields = (
  actual: string[],
  expected: string[],
  label: string,
) => expect(sorted(actual), label).toEqual(sorted(expected));

const fundingRust = read("native/src/funding_status.rs");
const deliveryRust = read("native/src/delivery.rs");
const coreRust = read("native/src/bin/core.rs");
const executionPolicyRust = read("native/src/execution_policy.rs");
const fundingTs = read("office/src/generated/funding.ts");
const deliveryTs = read("office/src/generated/deliveryPolicy.ts");
const providersTs = read("office/src/generated/providers.ts");
const coreApiTs = read("office/src/coreApi.ts");

describe("generated Office DTO drift gate against Rust", () => {
  it("keeps funding DTOs aligned with native funding/execution policy structs", () => {
    for (const [structName, tsName, rename] of [
      ["SubscriptionFundingStatus", "SubscriptionFundingStatus", "camelCase"],
      ["FundingQuotaStatus", "FundingQuotaStatus", "none"],
      ["RequestFundingStatus", "RequestFundingStatus", "camelCase"],
      ["RequestFundingScope", "RequestFundingScope", "camelCase"],
      ["RequestFundingRouteView", "RequestFundingRouteView", "camelCase"],
      [
        "RequestFundingDeclarationView",
        "RequestFundingDeclarationView",
        "camelCase",
      ],
      [
        "RequestFundingAdmissionView",
        "RequestFundingAdmissionView",
        "camelCase",
      ],
    ] as const) {
      expectSameFields(
        tsTypeFields(fundingTs, tsName),
        rustStructFields(fundingRust, structName, rename),
        `${tsName} fields`,
      );
    }
    expect(sorted(tsUnionValues(fundingTs, "RequestFundingVerdict"))).toEqual(
      sorted(
        rustEnumVariants(
          fundingRust,
          "RequestFundingVerdict",
          "SCREAMING_SNAKE_CASE",
        ),
      ),
    );
    expect(
      sorted(tsUnionValues(fundingTs, "OwnerControlledExtraUsage")),
    ).toEqual(
      sorted(
        rustEnumVariants(
          executionPolicyRust,
          "OwnerControlledExtraUsage",
          "SCREAMING_SNAKE_CASE",
        ),
      ),
    );
  });

  it("keeps delivery policy DTOs aligned with native delivery and Core responses", () => {
    expectSameFields(
      tsTypeFields(deliveryTs, "DeliveryPolicy"),
      rustStructFields(deliveryRust, "DeliveryPolicy", "camelCase"),
      "DeliveryPolicy fields",
    );
    expect(sorted(tsUnionValues(deliveryTs, "DeliveryMode"))).toEqual(
      sorted(
        rustEnumVariants(deliveryRust, "DeliveryMode", "SCREAMING_SNAKE_CASE"),
      ),
    );
    const getPolicyBody = functionBody(
      coreRust,
      "async fn get_delivery_policy(",
    );
    expectSameFields(
      tsTypeFields(deliveryTs, "ProjectDeliveryPolicyView"),
      objectKeysFromText(jsonObjectAfter(getPolicyBody, "Json(json!(")),
      "ProjectDeliveryPolicyView fields",
    );
    expectSameFields(
      tsTypeFields(deliveryTs, "DeliveryPolicyWrite"),
      rustStructFields(coreRust, "DeliveryPolicyBody", "none"),
      "DeliveryPolicyWrite fields",
    );
    const putPolicyBody = functionBody(
      coreRust,
      "async fn put_delivery_policy(",
    );
    expectSameFields(
      tsTypeFields(deliveryTs, "DeliveryPolicyUpdateResult"),
      objectKeysFromText(
        jsonObjectContaining(
          putPolicyBody,
          '"policy": policy,\n            "created": created',
        ),
      ),
      "DeliveryPolicyUpdateResult fields",
    );
  });

  it("keeps OpenSpec projection DTOs aligned with native OpenSpec read/archive models", () => {
    const openspecRust = read("native/src/openspec.rs");
    const generated = read("office/src/generated/officeApi.ts");
    const inlineFields = (typeName: string): string[] => {
      const match = new RegExp(`export type ${typeName} = ([^;]+);`).exec(
        generated,
      );
      if (!match) throw new Error(`missing generated type ${typeName}`);
      return [...match[1].matchAll(/(?:^|[{,]\s*)([A-Za-z0-9_]+)\??\s*:/g)].map(
        (field) => field[1],
      );
    };
    for (const [structName, tsName, rename] of [
      ["OpenSpecProjectionHashes", "OpenSpecProjectionHashes", "camelCase"],
      ["OpenSpecArtifactHash", "OpenSpecArtifactHash", "camelCase"],
      ["OpenSpecManifest", "OpenSpecManifest", "camelCase"],
      ["OpenSpecRenderedFile", "OpenSpecRenderedFile", "camelCase"],
      ["OpenSpecReadModel", "OpenSpecReadModel", "camelCase"],
      ["OpenSpecArchiveOutcome", "OpenSpecArchiveOutcome", "camelCase"],
    ] as const) {
      expectSameFields(
        inlineFields(tsName),
        rustStructFields(openspecRust, structName, rename),
        `${tsName} fields`,
      );
    }
    expectSameFields(
      inlineFields("OpenSpecArchiveRequest"),
      rustStructFields(coreRust, "OpenSpecArchiveInput", "camelCase"),
      "OpenSpecArchiveRequest fields",
    );
  });

  it("keeps provider extra-usage DTOs aligned with Core projection keys", () => {
    const body = functionBody(coreRust, "async fn provider_extra_usage_state(");
    const outer = jsonObjectAfter(body, "Ok(json!(");
    const outerKeys = objectKeysFromText(outer);
    expectSameFields(
      tsTypeFields(providersTs, "ProviderExtraUsageView"),
      outerKeys,
      "ProviderExtraUsageView fields",
    );
    const declarationInner = jsonObjectAfter(
      outer,
      "declaration.map(|value| json!(",
    );
    expectSameFields(
      tsTypeFields(providersTs, "ProviderExtraUsageDeclarationView"),
      objectKeysFromText(declarationInner),
      "ProviderExtraUsageDeclarationView fields",
    );
  });

  it("keeps the full Office API DTO surface generated from office_api.rs", () => {
    const generated = read("office/src/generated/officeApi.ts");
    expect(generated).toContain("// @generated");
    expect(
      generated.match(/^export type /gm)?.length ?? 0,
    ).toBeGreaterThanOrEqual(381);
    expect(coreApiTs).toContain('export type * from "./generated/officeApi";');
    expect(/^export (?:interface|type) [A-Z]/m.test(coreApiTs)).toBe(false);
  });

  it("re-exports migrated DTOs from coreApi without hand-written duplicates", () => {
    for (const [file, names] of [
      [
        "deliveryPolicy",
        [
          "DeliveryMode",
          "DeliveryPolicy",
          "DeliveryPolicyWrite",
          "ProjectDeliveryPolicyView",
          "DeliveryPolicyUpdateResult",
        ],
      ],
      [
        "funding",
        [
          "RequestFundingStatus",
          "RequestFundingVerdict",
          "SubscriptionFundingStatus",
        ],
      ],
      [
        "providers",
        ["ProviderExtraUsageView", "ProviderExtraUsageDeclarationView"],
      ],
    ] as const) {
      expect(coreApiTs).toContain(`from "./generated/${file}"`);
      for (const name of names) {
        expect(
          new RegExp(`export (?:interface|type) ${name}\\b`).test(coreApiTs),
          `${name} must not be hand-written in coreApi.ts`,
        ).toBe(false);
      }
    }
  });
});
