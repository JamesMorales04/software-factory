import { cleanup, configure } from "@testing-library/react";
import { afterEach } from "vitest";

// The full jsdom suite runs large Campaign/Agent surfaces with parallel
// workers. Keep the semantic queries patient under CPU contention; assertions
// are unchanged and a genuinely absent element still fails.
configure({ asyncUtilTimeout: 3_000 });

afterEach(() => {
  cleanup();
});
