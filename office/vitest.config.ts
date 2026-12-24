import react from "@vitejs/plugin-react";
import { defineConfig } from "vitest/config";

export default defineConfig({
  plugins: [react()],
  test: {
    environment: "jsdom",
    // Reduced from the previous 15s headroom after trimming slow test input
    // paths; still bounded well below the retired tolerance.
    testTimeout: 8_000,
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
