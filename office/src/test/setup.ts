import { cleanup, configure } from "@testing-library/react";
import { afterEach } from "vitest";

// Reduced from 3s: slow async queries now fail sooner, while retaining a small
// cushion for the large Campaign/Agent surfaces under parallel CPU load.
configure({ asyncUtilTimeout: 1_500 });

afterEach(() => {
  cleanup();
});
