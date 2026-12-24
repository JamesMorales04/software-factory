import { formatDateFor, formatNumberFor } from "./i18n/translate";
import type { Locale } from "./i18n/types";

export function formatTimestamp(
  value: string | number,
  locale: Locale = "en",
): string {
  return formatDateFor(locale, value);
}

export function shortId(value: string, length = 8): string {
  return value.length > length ? value.slice(0, length) : value;
}

export function formatCostMicros(value: number, locale: Locale = "en"): string {
  return `${formatNumberFor(locale, value)}µ`;
}
