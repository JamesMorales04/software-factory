import type { AgenticWorkGraph, AgenticWorkUnit } from "../coreApi";

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function isStringArray(value: unknown): value is string[] {
  return (
    Array.isArray(value) && value.every((entry) => typeof entry === "string")
  );
}

function isWorkUnit(value: unknown): value is AgenticWorkUnit {
  if (!isRecord(value)) return false;
  return (
    typeof value.id === "string" &&
    typeof value.title === "string" &&
    typeof value.objective === "string" &&
    isStringArray(value.dependsOn) &&
    isStringArray(value.paths) &&
    isStringArray(value.acceptance)
  );
}

export function parseJsonValue(raw: string): unknown | null {
  try {
    return JSON.parse(raw) as unknown;
  } catch {
    return null;
  }
}

export function parseAgenticWorkGraph(raw: string): AgenticWorkGraph | null {
  const value = parseJsonValue(raw);
  if (!isRecord(value)) return null;
  if (
    !Array.isArray(value.units) ||
    !value.units.every(isWorkUnit) ||
    !isStringArray(value.assumptions) ||
    !isStringArray(value.risks) ||
    !isStringArray(value.topologicalOrder) ||
    typeof value.graphSha256 !== "string"
  ) {
    return null;
  }
  return {
    units: value.units,
    assumptions: value.assumptions,
    risks: value.risks,
    topologicalOrder: value.topologicalOrder,
    graphSha256: value.graphSha256,
  };
}

function objectField(value: unknown, field: string): unknown | null {
  return isRecord(value) && field in value ? value[field] : null;
}

export function stringField(value: unknown, field: string): string | null {
  const fieldValue = objectField(value, field);
  return typeof fieldValue === "string" ? fieldValue : null;
}

export function stringArrayField(
  value: unknown,
  field: string,
): string[] | null {
  const fieldValue = objectField(value, field);
  return isStringArray(fieldValue) ? fieldValue : null;
}

export function arrayField(value: unknown, field: string): unknown[] | null {
  const fieldValue = objectField(value, field);
  return Array.isArray(fieldValue) ? fieldValue : null;
}
