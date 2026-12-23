import { render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { I18nProvider } from "../i18n";
import { ProviderFundingStatus } from "./ProviderFundingStatus";

const mocks = vi.hoisted(() => ({
  getProviderFundingStatus: vi.fn(),
}));

vi.mock("../coreApi", () => ({
  coreApi: mocks,
}));

const status = {
  provider: "provider-a",
  scope: "PROVIDER_STATUS",
  requestScoped: false,
  kind: "openai-compatible",
  route: "configured-route",
  configured: true,
  enabled: true,
  model: "model-a",
  settingsRevision: 7,
  authenticationClass: "API_KEY",
  coreVerifiable: false,
  admissible: false,
  entitlement: "NOT_RECORDED",
  extraUsage: "UNKNOWN",
  balanceFallback: "NOT_RECORDED",
  noChargeRoute: "NOT_RECORDED",
  quota: {
    state: "UNKNOWN",
    reason: "NO_PROVIDER_QUOTA_OBSERVATION_REQUIRED",
  },
  missingEvidence: ["PROVIDER_EVIDENCE"],
  note: "Provider status is scoped to this provider.",
};

function renderStatus(provider = "provider-a") {
  return render(
    <I18nProvider initialLocale="en">
      <ProviderFundingStatus provider={provider} />
    </I18nProvider>,
  );
}

describe("ProviderFundingStatus", () => {
  beforeEach(() => {
    mocks.getProviderFundingStatus.mockReset().mockResolvedValue(status);
  });

  it("shows provider-scoped status without a verified or admissible claim", async () => {
    renderStatus();
    expect(await screen.findByText("PROVIDER_STATUS")).toBeDefined();
    expect(screen.getByText("NOT VERIFIED")).toBeDefined();
    expect(screen.getByText("Not satisfied")).toBeDefined();
    expect(screen.getByText("UNKNOWN")).toBeDefined();
    expect(screen.getByText(/scoped to this provider/)).toBeDefined();
    expect(mocks.getProviderFundingStatus).toHaveBeenCalledWith("provider-a");
  });

  it("queries any provider id without a provider allowlist", async () => {
    renderStatus("fixture-provider");
    expect(await screen.findByText("PROVIDER_STATUS")).toBeDefined();
    expect(mocks.getProviderFundingStatus).toHaveBeenCalledWith(
      "fixture-provider",
    );
  });

  it("renders an unavailable state without inventing funding", async () => {
    mocks.getProviderFundingStatus.mockRejectedValue(new Error("offline"));
    renderStatus();
    expect(
      await screen.findByText(
        /funding status is unavailable from this Core build/,
      ),
    ).toBeDefined();
    expect(screen.queryByText("PROVIDER_STATUS")).toBeNull();
  });
});
