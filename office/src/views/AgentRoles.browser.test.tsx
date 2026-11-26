import { MemoryRouter } from "react-router-dom";
import { expect, test, vi } from "vitest";
import { page } from "vitest/browser";
import { render } from "vitest-browser-react";
import { I18nProvider } from "../i18n";
import {
  capabilitiesFixture,
  rolesFixture,
  runtimePolicyFixture,
  supervisorPolicyFixture,
} from "../test/agentRolesFixture";
import { AgentRoles } from "./AgentRoles";
import "../styles.css";

const mocks = vi.hoisted(() => ({
  listAgentRoles: vi.fn(),
  getAgentRole: vi.fn(),
  updateAgentRole: vi.fn(),
  updateAgentRoleDefault: vi.fn(),
  resetAgentRole: vi.fn(),
  agentRoleAudit: vi.fn(),
  listAgentModelCapabilities: vi.fn(),
  probeAgentModelCapability: vi.fn(),
  getAgentPolicies: vi.fn(),
  updateAgentRuntimePolicy: vi.fn(),
  updateAgentRuntimePolicyDefault: vi.fn(),
  resetAgentRuntimePolicy: vi.fn(),
  agentRuntimePolicyAudit: vi.fn(),
  updateAgentSupervisorPolicy: vi.fn(),
  updateAgentSupervisorPolicyDefault: vi.fn(),
  resetAgentSupervisorPolicy: vi.fn(),
  agentSupervisorPolicyAudit: vi.fn(),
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

test("keeps every role row and editor field reachable without page overflow", async () => {
  mocks.listAgentRoles.mockResolvedValue({ roles: rolesFixture });
  mocks.listAgentModelCapabilities.mockResolvedValue({
    capabilities: capabilitiesFixture,
  });
  mocks.getAgentPolicies.mockResolvedValue({
    runtime: runtimePolicyFixture,
    supervisor: supervisorPolicyFixture,
  });
  mocks.agentRoleAudit.mockResolvedValue({ audit: [] });
  mocks.agentRuntimePolicyAudit.mockResolvedValue({ audit: [] });
  mocks.agentSupervisorPolicyAudit.mockResolvedValue({ audit: [] });

  await render(
    <I18nProvider initialLocale="en">
      <MemoryRouter initialEntries={["/settings?tab=agents&role=lead"]}>
        <AgentRoles />
      </MemoryRouter>
    </I18nProvider>,
  );

  await expect
    .element(page.getByRole("heading", { name: "Agent roles and policies" }))
    .toBeVisible();

  for (const width of [1440, 834, 390, 320]) {
    await page.viewport(width, 900);
    await new Promise((resolve) => requestAnimationFrame(resolve));
    expect(document.documentElement.scrollWidth).toBeLessThanOrEqual(
      window.innerWidth + 1,
    );
    const row = document.querySelector(".agent-roles-matrix tbody tr");
    expect(row).not.toBeNull();
    const display = getComputedStyle(row as HTMLElement).display;
    if (width <= 900) {
      expect(display).toBe("block");
      expect(
        getComputedStyle(
          document.querySelector(".agent-roles-matrix thead") as HTMLElement,
        ).display,
      ).toBe("none");
      expect(
        getComputedStyle(
          document.querySelector(".agent-role-cell-label") as HTMLElement,
        ).display,
      ).toBe("block");
    } else {
      expect(display).toBe("table-row");
      expect(
        getComputedStyle(
          document.querySelector(".agent-role-cell-label") as HTMLElement,
        ).display,
      ).toBe("none");
    }
    await expect
      .element(page.getByLabelText("Max input tokens"))
      .toBeInTheDocument();
    await expect
      .element(page.getByRole("button", { name: "Save revision" }).first())
      .toBeVisible();
  }

  await page.viewport(390, 900);
  await new Promise((resolve) => requestAnimationFrame(resolve));
  expect(
    getComputedStyle(
      document.querySelector(".agent-role-capability-table") as HTMLElement,
    ).display,
  ).toBe("block");
  expect(
    getComputedStyle(
      document.querySelector(".agent-role-cell-label-compact") as HTMLElement,
    ).display,
  ).toBe("block");
});
