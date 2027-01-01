import { describe, it, expect, vi, beforeEach, afterEach } from "vitest";
import {
  buildGlobalContext,
  getTelemetrySessionId,
  initTelemetry,
  resetTelemetryForTests,
  resolveTelemetryConfig,
  trackAction,
  trackError,
} from "./telemetry";

const sdk = vi.hoisted(() => ({
  rumInit: vi.fn(),
  rumSetGlobalContextProperty: vi.fn(),
  rumSetUser: vi.fn(),
  rumAddAction: vi.fn(),
  rumGetInternalContext: vi.fn(() => ({ session_id: "session-123" })),
  logsInit: vi.fn(),
  logsSetGlobalContextProperty: vi.fn(),
  logsSetUser: vi.fn(),
  logsLoggerError: vi.fn(),
}));

vi.mock("@openobserve/browser-rum", () => ({
  openobserveRum: {
    init: sdk.rumInit,
    setGlobalContextProperty: sdk.rumSetGlobalContextProperty,
    setUser: sdk.rumSetUser,
    addAction: sdk.rumAddAction,
    getInternalContext: sdk.rumGetInternalContext,
  },
}));

vi.mock("@openobserve/browser-logs", () => ({
  openobserveLogs: {
    init: sdk.logsInit,
    setGlobalContextProperty: sdk.logsSetGlobalContextProperty,
    setUser: sdk.logsSetUser,
    logger: { error: sdk.logsLoggerError },
  },
}));

describe("resolveTelemetryConfig", () => {
  it("is disabled by default when the RUM token is empty", () => {
    const cfg = resolveTelemetryConfig({}, { hostname: "asus", origin: "http://asus:9697" });
    expect(cfg.enabled).toBe(false);
    expect(cfg.token).toBe("");
    expect(cfg.site).toBe("observe.home.arpa");
    expect(cfg.service).toBe("soundthis");
    expect(cfg.env).toBe("homelab");
    expect(cfg.organizationIdentifier).toBe("default");
    expect(cfg.apiVersion).toBe("v1");
    expect(cfg.host).toBe("asus");
    expect(cfg.insecureHTTP).toBe(true);
    expect(cfg.sessionSampleRate).toBe(100);
    expect(cfg.telemetrySampleRate).toBe(20);
    expect(cfg.applicationId).toBe("soundthis");
    expect(cfg.version).toBe(__APP_VERSION__);
  });

  it("requires both the enabled flag and a non-empty token", () => {
    const disabledByFlag = resolveTelemetryConfig(
      {
        VITE_OBSERVABILITY_ENABLED: "false",
        VITE_OBSERVABILITY_RUM_TOKEN: "rum-token",
      },
      { hostname: "asus" },
    );
    expect(disabledByFlag.enabled).toBe(false);

    const enabled = resolveTelemetryConfig(
      {
        VITE_OBSERVABILITY_ENABLED: "true",
        VITE_OBSERVABILITY_RUM_TOKEN: "rum-token",
      },
      { hostname: "asus" },
    );
    expect(enabled.enabled).toBe(true);
    expect(enabled.token).toBe("rum-token");
  });

  it("honors all environment overrides", () => {
    const cfg = resolveTelemetryConfig(
      {
        VITE_OBSERVABILITY_ENABLED: "yes",
        VITE_OBSERVABILITY_RUM_TOKEN: "rum-token",
        VITE_OBSERVABILITY_SITE: "observe.example.test:5080",
        VITE_OBSERVABILITY_ORG: "myorg",
        VITE_OBSERVABILITY_API_VERSION: "v2",
        VITE_OBSERVABILITY_SERVICE: "soundthis-web",
        VITE_OBSERVABILITY_ENV: "dev",
        VITE_OBSERVABILITY_VERSION: "9.9.9",
        VITE_OBSERVABILITY_GIT_SHA: "deadbeef",
        VITE_OBSERVABILITY_RELEASE_DATETIME: "2027-01-01T00:00:00Z",
        VITE_OBSERVABILITY_HOST: "asus",
        VITE_OBSERVABILITY_INSECURE_HTTP: "false",
        VITE_OBSERVABILITY_SESSION_SAMPLE_RATE: "50",
        VITE_OBSERVABILITY_TELEMETRY_SAMPLE_RATE: "10",
        VITE_OBSERVABILITY_APPLICATION_ID: "app-1",
      },
      { hostname: "other-pc", origin: "http://other-pc:8080" },
    );
    expect(cfg.enabled).toBe(true);
    expect(cfg.site).toBe("observe.example.test:5080");
    expect(cfg.organizationIdentifier).toBe("myorg");
    expect(cfg.apiVersion).toBe("v2");
    expect(cfg.service).toBe("soundthis-web");
    expect(cfg.env).toBe("dev");
    expect(cfg.version).toBe("9.9.9");
    expect(cfg.gitSha).toBe("deadbeef");
    expect(cfg.releaseDatetime).toBe("2027-01-01T00:00:00Z");
    expect(cfg.host).toBe("asus");
    expect(cfg.insecureHTTP).toBe(false);
    expect(cfg.sessionSampleRate).toBe(50);
    expect(cfg.telemetrySampleRate).toBe(10);
    expect(cfg.applicationId).toBe("app-1");
  });

  it("falls back to location host when VITE_OBSERVABILITY_HOST is absent", () => {
    const cfg = resolveTelemetryConfig({}, { hostname: "192.168.15.8" });
    expect(cfg.host).toBe("192.168.15.8");
  });
});

describe("buildGlobalContext", () => {
  it("tags the web client separately from the server host", () => {
    const config = resolveTelemetryConfig(
      { VITE_OBSERVABILITY_HOST: "asus" },
      { hostname: "asus", origin: "http://asus:9697" },
    );
    const ctx = buildGlobalContext(config);
    expect(ctx.client).toBe("webui");
    expect(ctx.server_host).toBe("asus");
    expect(ctx.serving_host).toBe(window.location.hostname);
    expect(ctx.serving_origin).toBe(window.location.origin);
    expect(ctx.service).toBe("soundthis");
    expect(ctx.env).toBe("homelab");
  });

  it("uses the location host as server_host when not configured", () => {
    const config = resolveTelemetryConfig({}, { hostname: "other-pc" });
    const ctx = buildGlobalContext(config);
    expect(ctx.server_host).toBe("other-pc");
    expect(ctx.client).toBe("webui");
  });
});

describe("telemetry runtime", () => {
  beforeEach(() => {
    resetTelemetryForTests();
    vi.clearAllMocks();
  });

  afterEach(() => {
    vi.unstubAllEnvs();
    resetTelemetryForTests();
  });

  it("is a no-op when disabled (empty token)", async () => {
    vi.stubEnv("VITE_OBSERVABILITY_RUM_TOKEN", "");
    await initTelemetry();
    expect(sdk.rumInit).not.toHaveBeenCalled();
    expect(sdk.logsInit).not.toHaveBeenCalled();
    trackAction("player:play", { playing: true });
    trackError("handled error", { area: "player" });
    expect(sdk.rumAddAction).not.toHaveBeenCalled();
    expect(sdk.logsLoggerError).not.toHaveBeenCalled();
    expect(getTelemetrySessionId()).toBeUndefined();
  });

  it("initializes RUM + logs once with global context, user, and flushable actions", async () => {
    vi.stubEnv("VITE_OBSERVABILITY_ENABLED", "true");
    vi.stubEnv("VITE_OBSERVABILITY_RUM_TOKEN", "rum-test-token");
    vi.stubEnv("VITE_OBSERVABILITY_HOST", "asus");

    // Action queued before init completes is flushed after init.
    trackAction("player:play", { playing: true });
    await initTelemetry();
    await initTelemetry(); // idempotent

    expect(sdk.rumInit).toHaveBeenCalledTimes(1);
    expect(sdk.logsInit).toHaveBeenCalledTimes(1);

    const rumInitArg = sdk.rumInit.mock.calls[0][0];
    expect(rumInitArg.clientToken).toBe("rum-test-token");
    expect(rumInitArg.service).toBe("soundthis");
    expect(rumInitArg.env).toBe("homelab");
    expect(rumInitArg.trackUserInteractions).toBe(true);
    expect(rumInitArg.trackResources).toBe(true);
    expect(rumInitArg.trackLongTasks).toBe(true);
    expect(rumInitArg.defaultPrivacyLevel).toBe("mask-user-input");
    expect(rumInitArg.sessionReplaySampleRate).toBe(0);
    expect(rumInitArg.applicationId).toBe("soundthis");

    const logsInitArg = sdk.logsInit.mock.calls[0][0];
    expect(logsInitArg.forwardErrorsToLogs).toBe(true);
    expect(logsInitArg.clientToken).toBe("rum-test-token");

    const contextKeys = sdk.rumSetGlobalContextProperty.mock.calls.map((c) => c[0]);
    expect(contextKeys).toContain("client");
    expect(contextKeys).toContain("server_host");
    expect(contextKeys).toContain("serving_host");
    const clientProp = sdk.rumSetGlobalContextProperty.mock.calls.find(
      (c) => c[0] === "client",
    );
    expect(clientProp?.[1]).toBe("webui");
    const serverHostProp = sdk.rumSetGlobalContextProperty.mock.calls.find(
      (c) => c[0] === "server_host",
    );
    expect(serverHostProp?.[1]).toBe("asus");

    expect(sdk.rumSetUser).toHaveBeenCalledTimes(1);
    expect(sdk.rumSetUser.mock.calls[0][0].client).toBe("webui");
    expect(sdk.logsSetUser).toHaveBeenCalledTimes(1);

    expect(sdk.rumAddAction).toHaveBeenCalledWith("player:play", { playing: true });

    trackAction("player:volume", { volume: 0.5 });
    expect(sdk.rumAddAction).toHaveBeenLastCalledWith("player:volume", { volume: 0.5 });

    trackError("handled error", { area: "player" });
    expect(sdk.logsLoggerError).toHaveBeenCalledWith("handled error", { area: "player" });

    expect(getTelemetrySessionId()).toBe("session-123");
  });

  it("swallows SDK action errors", async () => {
    vi.stubEnv("VITE_OBSERVABILITY_ENABLED", "true");
    vi.stubEnv("VITE_OBSERVABILITY_RUM_TOKEN", "rum-test-token");
    await initTelemetry();
    sdk.rumAddAction.mockImplementationOnce(() => {
      throw new Error("sdk failure");
    });
    expect(() => trackAction("player:play", {})).not.toThrow();
    sdk.logsLoggerError.mockImplementationOnce(() => {
      throw new Error("sdk failure");
    });
    expect(() => trackError("boom", {})).not.toThrow();
  });
});
