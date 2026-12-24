import { beforeEach, describe, expect, it, vi } from "vitest";
import {
  bootstrapOwner,
  coreApi,
  getAuthSession,
  logoutCurrentDevice,
  onUnauthorized,
} from "./coreApi";

function jsonResponse(body: unknown, status = 200) {
  return {
    ok: status >= 200 && status < 300,
    status,
    json: async () => body,
    text: async () => JSON.stringify(body),
  } as Response;
}

function setCookie(value: string) {
  Object.defineProperty(document, "cookie", {
    configurable: true,
    get: () => value,
  });
}

describe("Office device-session API", () => {
  beforeEach(() => {
    vi.restoreAllMocks();
    setCookie("");
  });

  it("loads the cookie session without sending a bearer credential", async () => {
    const fetchMock = vi
      .spyOn(globalThis, "fetch")
      .mockResolvedValue(
        jsonResponse({ authenticated: true, device: { id: "device-1" } }),
      );

    await getAuthSession();

    expect(fetchMock).toHaveBeenCalledWith(
      "/core-api/auth/session",
      expect.objectContaining({ credentials: "same-origin" }),
    );
    const [, request] = fetchMock.mock.calls[0] ?? [];
    expect(new Headers(request?.headers).has("authorization")).toBe(false);
  });

  it("submits owner confirmation in the request body and uses the CSRF cookie", async () => {
    setCookie("factory_csrf=csrf-value");
    const fetchMock = vi
      .spyOn(globalThis, "fetch")
      .mockResolvedValue(
        jsonResponse({ authenticated: true, device: { id: "device-1" } }),
      );

    await bootstrapOwner("one-time-confirmation", "Workstation");

    const [url, request] = fetchMock.mock.calls[0] ?? [];
    expect(url).toBe("/core-api/auth/bootstrap");
    expect(request?.credentials).toBe("same-origin");
    expect(request?.body).toBe(
      JSON.stringify({
        code: "one-time-confirmation",
        deviceName: "Workstation",
      }),
    );
    expect(String(request?.body)).not.toMatch(/https?:\/\//);
    expect(new Headers(request?.headers).has("authorization")).toBe(false);
  });

  it("sends CSRF on logout and does not persist a session token", async () => {
    setCookie("factory_csrf=csrf-value");
    const fetchMock = vi
      .spyOn(globalThis, "fetch")
      .mockResolvedValue(jsonResponse(undefined, 204));

    await logoutCurrentDevice();

    const [url, request] = fetchMock.mock.calls[0] ?? [];
    expect(url).toBe("/core-api/auth/logout");
    expect(new Headers(request?.headers).get("x-factory-csrf")).toBe(
      "csrf-value",
    );
    expect(new Headers(request?.headers).has("authorization")).toBe(false);
    expect(sessionStorage.length).toBe(0);
  });
  it("notifies central unauthorized listeners when an authenticated API call returns 401", async () => {
    const fetchMock = vi
      .spyOn(globalThis, "fetch")
      .mockResolvedValue(
        jsonResponse({ error: "device session expired" }, 401),
      );
    const listener = vi.fn();
    const unsubscribe = onUnauthorized(listener);
    try {
      await expect(coreApi.listProjects()).rejects.toMatchObject({
        status: 401,
        code: null,
      });
      expect(listener).toHaveBeenCalledTimes(1);
      expect(listener.mock.calls[0]?.[0]).toMatchObject({
        status: 401,
        message: "device session expired",
      });
      unsubscribe();
      fetchMock.mockResolvedValueOnce(
        jsonResponse({ error: "device session expired" }, 401),
      );
      await expect(coreApi.listProjects()).rejects.toMatchObject({
        status: 401,
      });
      expect(listener).toHaveBeenCalledTimes(1);
    } finally {
      unsubscribe();
    }
  });
});
