import react from "@vitejs/plugin-react";
import { defineConfig } from "vitest/config";

export default defineConfig({
  plugins: [react()],
  test: {
    environment: "jsdom",
    // Headroom for the large Agent roles/Campaign surfaces when the full
    // jsdom suite runs with parallel workers. Assertions are unchanged; a
    // hung test still fails.
    testTimeout: 15_000,
    setupFiles: ["./src/test/setup.ts"],
    include: ["src/**/*.test.{ts,tsx}"],
    exclude: [
      "e2e-browser/**",
      "node_modules/**",
      "src/**/*.browser.test.{ts,tsx}",
    ],
    css: false,
  },
});
