import { expect, test, vi } from "vitest";
import { page } from "vitest/browser";
import { render } from "vitest-browser-react";
import { I18nProvider } from "../i18n";
import {
  toolCatalogEntriesFixture,
  toolCatalogSourcesFixture,
  toolGrantsFixture,
  toolOwnerRequestsFixture,
  toolPolicyViewFixture,
} from "../test/toolGrantsFixture";
import { ToolGrants } from "./ToolGrants";
import "../styles.css";

const mocks = vi.hoisted(() => ({
  getToolGrantPolicy: vi.fn(),
  updateToolGrantPolicy: vi.fn(),
  resetToolGrantPolicy: vi.fn(),
  toolGrantPolicyAudit: vi.fn(),
  listToolCatalogSources: vi.fn(),
  registerToolCatalogSource: vi.fn(),
  trustToolCatalogSource: vi.fn(),
  listToolCatalog: vi.fn(),
  listToolGrants: vi.fn(),
  getToolGrant: vi.fn(),
  revokeToolGrant: vi.fn(),
  listToolRequests: vi.fn(),
  resolveToolRequest: vi.fn(),
  listToolOwnerRequests: vi.fn(),
  decideToolOwnerRequest: vi.fn(),
}));

vi.mock("../coreApi", () => {
  class CoreApiError extends Error {
    readonly status = 500;
    readonly code = null;
    readonly reason = null;
    readonly body = null;
  }
  return { coreApi: mocks, CoreApiError };
});

function prepareMocks() {
  mocks.getToolGrantPolicy.mockResolvedValue(toolPolicyViewFixture);
  mocks.toolGrantPolicyAudit.mockResolvedValue({ audit: [] });
  mocks.listToolCatalogSources.mockResolvedValue({
    sources: toolCatalogSourcesFixture,
  });
  mocks.listToolCatalog.mockResolvedValue({
    entries: toolCatalogEntriesFixture,
  });
  mocks.listToolGrants.mockResolvedValue({ grants: toolGrantsFixture });
  mocks.listToolOwnerRequests.mockResolvedValue({
    requests: toolOwnerRequestsFixture,
  });
  mocks.updateToolGrantPolicy.mockResolvedValue(toolPolicyViewFixture);
  mocks.resetToolGrantPolicy.mockResolvedValue(toolPolicyViewFixture);
  mocks.registerToolCatalogSource.mockResolvedValue(
    toolCatalogSourcesFixture[3],
  );
  mocks.trustToolCatalogSource.mockResolvedValue(toolCatalogSourcesFixture[3]);
  mocks.revokeToolGrant.mockResolvedValue(toolGrantsFixture[0]);
  mocks.decideToolOwnerRequest.mockResolvedValue({
    request: null,
    grant: null,
    ownerRequest: toolOwnerRequestsFixture[0],
    fallbackPermitted: false,
  });
}

async function renderToolGrants() {
  await render(
    <I18nProvider initialLocale="en">
      <ToolGrants />
    </I18nProvider>,
  );
  await expect
    .element(page.getByRole("heading", { name: "Tool grants and acquisition" }))
    .toBeVisible();
  await expect
    .element(page.getByRole("heading", { name: "Tool acquisition policy" }))
    .toBeVisible();
}

test("keeps policy, catalog, grants and owner requests usable at every viewport", async () => {
  prepareMocks();
  await renderToolGrants();

  for (const width of [1440, 834, 390, 320]) {
    await page.viewport(width, 900);
    await new Promise((resolve) => requestAnimationFrame(resolve));
    expect(document.documentElement.scrollWidth).toBeLessThanOrEqual(
      window.innerWidth + 1,
    );
    await expect
      .element(page.getByLabelText("Disposition for Network"))
      .toBeVisible();
    await expect
      .element(page.getByRole("heading", { name: "Trusted catalog" }))
      .toBeVisible();
    await expect
      .element(page.getByRole("heading", { name: "Temporary grants" }))
      .toBeVisible();
    await expect
      .element(page.getByRole("heading", { name: "Owner requests" }))
      .toBeVisible();
  }

  await page.viewport(834, 900);
  await new Promise((resolve) => requestAnimationFrame(resolve));
  const thead = document.querySelector(
    "[data-testid='tool-grants-panel'] thead",
  ) as HTMLElement;
  expect(getComputedStyle(thead).position).toBe("absolute");
  const firstClassRow = document.querySelector(
    ".tool-grants-class-row",
  ) as HTMLElement;
  expect(getComputedStyle(firstClassRow).gridTemplateColumns).not.toBe("");
});

test("moves focus to the destructive confirmation reason", async () => {
  prepareMocks();
  await renderToolGrants();
  await page.viewport(1440, 900);

  const writeGrant = page.getByTitle("grant-active-write-1");
  await expect.element(writeGrant).toBeVisible();
  const row = (await writeGrant.element()).closest("tr") as HTMLElement;
  const revoke = row.querySelector("button") as HTMLButtonElement | null;
  expect(revoke).not.toBeNull();
  revoke?.click();

  await expect
    .element(
      page.getByRole("heading", {
        name: /Revoke the grant for write_file/,
      }),
    )
    .toBeVisible();
  await expect.element(page.getByLabelText("Revocation reason")).toBeVisible();
  await new Promise((resolve) => requestAnimationFrame(resolve));
  expect(document.activeElement?.textContent).toContain("Revoke grant");
});
