import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { I18nProvider } from "../../i18n";
import { ErrorState, LoadingState } from "./Surface";

describe("Surface localized defaults", () => {
  it("uses localized error and loading defaults outside explicit labels", () => {
    render(
      <I18nProvider initialLocale="es">
        <ErrorState message="Fallo de Core" />
        <LoadingState />
      </I18nProvider>,
    );
    expect(
      screen.getByRole("heading", { name: "Algo salió mal" }),
    ).toBeDefined();
    expect(screen.getByRole("status").textContent).toContain("Cargando…");
  });
});
