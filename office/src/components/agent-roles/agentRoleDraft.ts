import type {
  AgentModelCapabilities,
  AgentRoleRoute,
  AgentRoleRouteInput,
  AgentThinking,
} from "../../coreApi";
import type { Translate } from "../../i18n";

export const THINKING_OPTIONS: AgentThinking[] = [
  "default",
  "low",
  "medium",
  "high",
];

const ROLE_LIMITS = {
  maxInputTokens: 10_000_000,
  maxOutputTokens: 1_000_000,
  timeoutSeconds: 3_600,
  maxRetries: 10,
  maxConcurrency: 32,
} as const;

export interface AgentRoleDraft {
  enabled: boolean;
  provider: string;
  model: string;
  baseUrl: string;
  thinking: AgentThinking;
  maxInputTokens: string;
  maxOutputTokens: string;
  timeoutSeconds: string;
  maxRetries: string;
  maxConcurrency: string;
  fallbackPolicy: "FAIL_CLOSED" | "DECLARED_ROUTE";
  fallbackProvider: string;
  fallbackModel: string;
  fallbackThinking: AgentThinking;
}

export type AgentRoleField =
  | "enabled"
  | "provider"
  | "model"
  | "baseUrl"
  | "thinking"
  | "maxInputTokens"
  | "maxOutputTokens"
  | "timeoutSeconds"
  | "maxRetries"
  | "maxConcurrency"
  | "fallbackPolicy"
  | "fallback";

export type AgentRoleFieldErrors = Partial<Record<AgentRoleField, string>>;

export function roleDraftFromRoute(route: AgentRoleRoute): AgentRoleDraft {
  return {
    enabled: route.enabled,
    provider: route.provider,
    model: route.model,
    baseUrl: route.baseUrl,
    thinking: route.thinking,
    maxInputTokens: String(route.maxInputTokens),
    maxOutputTokens: String(route.maxOutputTokens),
    timeoutSeconds: String(route.timeoutSeconds),
    maxRetries: String(route.maxRetries),
    maxConcurrency: String(route.maxConcurrency),
    fallbackPolicy: route.fallbackPolicy,
    fallbackProvider: route.fallback?.provider ?? "",
    fallbackModel: route.fallback?.model ?? "",
    fallbackThinking: route.fallback?.thinking ?? "default",
  };
}

function parseInteger(
  value: string,
  minimum: number,
  maximum: number,
): number | null {
  const trimmed = value.trim();
  if (!/^\d+$/.test(trimmed)) return null;
  const parsed = Number(trimmed);
  if (!Number.isSafeInteger(parsed)) return null;
  return parsed >= minimum && parsed <= maximum ? parsed : null;
}

export function parseIntegerField(
  value: string,
  minimum: number,
  maximum: number,
): number | null {
  return parseInteger(value, minimum, maximum);
}

function validateBaseUrl(value: string): boolean {
  if (value === "") return true;
  let url: URL;
  try {
    url = new URL(value);
  } catch {
    return false;
  }
  if (url.protocol !== "https:" && url.protocol !== "http:") return false;
  const host = url.hostname;
  if (
    url.protocol === "http:" &&
    !["localhost", "127.0.0.1", "::1", "[::1]"].includes(host)
  ) {
    return false;
  }
  return (
    host !== "" &&
    url.username === "" &&
    url.password === "" &&
    url.search === "" &&
    url.hash === ""
  );
}

function capabilityFor(
  capabilities: AgentModelCapabilities[],
  provider: string,
  model: string,
): AgentModelCapabilities | null {
  return (
    capabilities.find(
      (entry) => entry.provider === provider && entry.model === model,
    ) ?? null
  );
}

export function validateAgentRoleDraft(
  draft: AgentRoleDraft,
  capabilities: AgentModelCapabilities[],
  t: Translate,
): AgentRoleFieldErrors {
  const errors: AgentRoleFieldErrors = {};
  const provider = draft.provider.trim();

  if (draft.enabled && provider === "") {
    errors.provider = t("agentRoles.validation.providerRequired");
  }
  if (draft.enabled && draft.model.trim() === "") {
    errors.model = t("agentRoles.validation.modelRequired");
  }
  if (provider !== "" && draft.model.trim() === "") {
    errors.model = t("agentRoles.validation.modelRequired");
  }
  if (provider === "" && draft.model.trim() !== "") {
    errors.provider = t("agentRoles.validation.providerRequired");
  }
  if (draft.model !== draft.model.trim() || /\s/.test(draft.model)) {
    errors.model = t("agentRoles.validation.modelWhitespace");
  }
  if (draft.model.length > 128) {
    errors.model = t("agentRoles.validation.modelTooLong");
  }
  if (!validateBaseUrl(draft.baseUrl.trim())) {
    errors.baseUrl = t("agentRoles.validation.baseUrl");
  }

  const fieldRanges: Array<{
    field:
      | "maxInputTokens"
      | "maxOutputTokens"
      | "timeoutSeconds"
      | "maxRetries"
      | "maxConcurrency";
    label: string;
    minimum: number;
    maximum: number;
  }> = [
    {
      field: "maxInputTokens",
      label: t("agentRoles.route.maxInputTokens"),
      minimum: 1,
      maximum: ROLE_LIMITS.maxInputTokens,
    },
    {
      field: "maxOutputTokens",
      label: t("agentRoles.route.maxOutputTokens"),
      minimum: 1,
      maximum: ROLE_LIMITS.maxOutputTokens,
    },
    {
      field: "timeoutSeconds",
      label: t("agentRoles.route.timeoutSeconds"),
      minimum: 1,
      maximum: ROLE_LIMITS.timeoutSeconds,
    },
    {
      field: "maxRetries",
      label: t("agentRoles.route.maxRetries"),
      minimum: 0,
      maximum: ROLE_LIMITS.maxRetries,
    },
    {
      field: "maxConcurrency",
      label: t("agentRoles.route.maxConcurrency"),
      minimum: 1,
      maximum: ROLE_LIMITS.maxConcurrency,
    },
  ];
  for (const range of fieldRanges) {
    if (
      parseInteger(draft[range.field], range.minimum, range.maximum) === null
    ) {
      errors[range.field] = t("agentRoles.validation.range", {
        field: range.label,
        min: range.minimum,
        max: range.maximum,
      });
    }
  }

  const capability = capabilityFor(capabilities, provider, draft.model.trim());
  if (provider !== "" && draft.model.trim() !== "" && capability === null) {
    errors.model = t("agentRoles.validation.capabilityUnknown", {
      provider,
      model: draft.model.trim(),
    });
  }
  if (capability) {
    const input = parseInteger(
      draft.maxInputTokens,
      1,
      ROLE_LIMITS.maxInputTokens,
    );
    const output = parseInteger(
      draft.maxOutputTokens,
      1,
      ROLE_LIMITS.maxOutputTokens,
    );
    if (
      input !== null &&
      capability.declaredMaxContextTokens > 0 &&
      input > capability.declaredMaxContextTokens
    ) {
      errors.maxInputTokens = t("agentRoles.validation.inputExceedsContext", {
        max: capability.declaredMaxContextTokens,
      });
    }
    if (
      output !== null &&
      capability.declaredMaxOutputTokens > 0 &&
      output > capability.declaredMaxOutputTokens
    ) {
      errors.maxOutputTokens = t("agentRoles.validation.outputExceedsModel", {
        max: capability.declaredMaxOutputTokens,
      });
    }
    if (
      input !== null &&
      output !== null &&
      capability.declaredMaxContextTokens > 0 &&
      input + output > capability.declaredMaxContextTokens
    ) {
      errors.maxOutputTokens = t("agentRoles.validation.contextOverflow", {
        max: capability.declaredMaxContextTokens,
      });
    }
  }

  if (draft.fallbackPolicy === "DECLARED_ROUTE") {
    const fallbackProvider = draft.fallbackProvider.trim();
    const fallbackModel = draft.fallbackModel.trim();
    if (fallbackProvider === "" || fallbackModel === "") {
      errors.fallback = t("agentRoles.validation.fallbackRequired");
    } else {
      if (
        fallbackProvider === provider &&
        fallbackModel === draft.model.trim() &&
        draft.fallbackThinking === draft.thinking
      ) {
        errors.fallback = t("agentRoles.validation.fallbackSame");
      } else if (
        capabilityFor(capabilities, fallbackProvider, fallbackModel) === null
      ) {
        errors.fallback = t("agentRoles.validation.fallbackCapabilityUnknown", {
          provider: fallbackProvider,
          model: fallbackModel,
        });
      }
    }
  }

  return errors;
}

export function roleDraftToInput(draft: AgentRoleDraft): AgentRoleRouteInput {
  return {
    enabled: draft.enabled,
    provider: draft.provider.trim(),
    model: draft.model.trim(),
    baseUrl: draft.baseUrl.trim(),
    thinking: draft.thinking,
    maxInputTokens: Number(draft.maxInputTokens),
    maxOutputTokens: Number(draft.maxOutputTokens),
    timeoutSeconds: Number(draft.timeoutSeconds),
    maxRetries: Number(draft.maxRetries),
    maxConcurrency: Number(draft.maxConcurrency),
    fallbackPolicy: draft.fallbackPolicy,
    fallback:
      draft.fallbackPolicy === "DECLARED_ROUTE"
        ? {
            provider: draft.fallbackProvider.trim(),
            model: draft.fallbackModel.trim(),
            thinking: draft.fallbackThinking,
          }
        : null,
  };
}
