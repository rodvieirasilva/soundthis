export interface TelemetryEnv {
  [key: string]: string | boolean | number | undefined;
}

export interface TelemetryLocation {
  hostname?: string;
  host?: string;
  origin?: string;
}

export interface TelemetryConfig {
  enabled: boolean;
  token: string;
  site: string;
  organizationIdentifier: string;
  apiVersion: string;
  service: string;
  env: string;
  version: string;
  gitSha: string;
  releaseDatetime: string;
  host: string;
  insecureHTTP: boolean;
  sessionSampleRate: number;
  telemetrySampleRate: number;
  applicationId: string;
}

type RumApi = (typeof import("@openobserve/browser-rum"))["openobserveRum"];
type LogsApi = (typeof import("@openobserve/browser-logs"))["openobserveLogs"];

const CLIENT_ID_KEY = "soundthis_client_id";
const MAX_PENDING_ACTIONS = 50;

let initPromise: Promise<void> | null = null;
let rumApi: RumApi | null = null;
let logsApi: LogsApi | null = null;
let resolvedConfig: TelemetryConfig | null = null;
let pendingActions: Array<{ name: string; context?: Record<string, unknown> }> = [];

function readString(env: TelemetryEnv, key: string): string | undefined {
  const value = env[key];
  if (typeof value === "string") {
    const trimmed = value.trim();
    return trimmed.length > 0 ? trimmed : undefined;
  }
  if (typeof value === "boolean" || typeof value === "number") {
    return String(value);
  }
  return undefined;
}

function readBool(env: TelemetryEnv, key: string, fallback: boolean): boolean {
  const value = readString(env, key);
  if (value === undefined) return fallback;
  const lower = value.toLowerCase();
  if (["1", "true", "yes", "on"].includes(lower)) return true;
  if (["0", "false", "no", "off"].includes(lower)) return false;
  return fallback;
}

function readNumber(env: TelemetryEnv, key: string, fallback: number): number {
  const value = readString(env, key);
  if (value === undefined) return fallback;
  const parsed = Number(value);
  return Number.isFinite(parsed) ? parsed : fallback;
}

/**
 * Resolves RUM configuration from Vite build/runtime env.
 * RUM is disabled when the token is empty, regardless of the enabled flag.
 */
export function resolveTelemetryConfig(
  env: TelemetryEnv,
  location?: TelemetryLocation,
): TelemetryConfig {
  const token = readString(env, "VITE_OBSERVABILITY_RUM_TOKEN") ?? "";
  const enabledFlag = readBool(env, "VITE_OBSERVABILITY_ENABLED", true);
  const service = readString(env, "VITE_OBSERVABILITY_SERVICE") ?? "soundthis";
  const locationHost = (location?.hostname || location?.host || "").trim();
  const host = readString(env, "VITE_OBSERVABILITY_HOST") ?? locationHost;

  return {
    enabled: enabledFlag && token.length > 0,
    token,
    site: readString(env, "VITE_OBSERVABILITY_SITE") ?? "observe.home.arpa",
    organizationIdentifier: readString(env, "VITE_OBSERVABILITY_ORG") ?? "default",
    apiVersion: readString(env, "VITE_OBSERVABILITY_API_VERSION") ?? "v1",
    service,
    env: readString(env, "VITE_OBSERVABILITY_ENV") ?? "homelab",
    version: readString(env, "VITE_OBSERVABILITY_VERSION") ?? __APP_VERSION__,
    gitSha: readString(env, "VITE_OBSERVABILITY_GIT_SHA") ?? "unknown",
    releaseDatetime:
      readString(env, "VITE_OBSERVABILITY_RELEASE_DATETIME") ?? "unknown",
    host,
    insecureHTTP: readBool(env, "VITE_OBSERVABILITY_INSECURE_HTTP", true),
    sessionSampleRate: readNumber(env, "VITE_OBSERVABILITY_SESSION_SAMPLE_RATE", 100),
    telemetrySampleRate: readNumber(env, "VITE_OBSERVABILITY_TELEMETRY_SAMPLE_RATE", 20),
    applicationId:
      readString(env, "VITE_OBSERVABILITY_APPLICATION_ID") ?? service,
  };
}

function currentLocation(): TelemetryLocation {
  if (typeof window === "undefined" || !window.location) {
    return {};
  }
  return {
    hostname: window.location.hostname,
    host: window.location.host,
    origin: window.location.origin,
  };
}

export function getTelemetryConfig(): TelemetryConfig {
  if (!resolvedConfig) {
    resolvedConfig = resolveTelemetryConfig(import.meta.env, currentLocation());
  }
  return resolvedConfig;
}

/**
 * Builds the global RUM context that separates the backend (service/host) from
 * the web UI (client=webui) and the machine actually serving the page.
 */
export function buildGlobalContext(config: TelemetryConfig): Record<string, string> {
  const loc = currentLocation();
  const servingHost = (loc.hostname || loc.host || "unknown").trim() || "unknown";
  return {
    client: "webui",
    server_host: config.host || servingHost,
    serving_host: servingHost,
    serving_origin: loc.origin || "unknown",
    service: config.service,
    env: config.env,
    version: config.version,
    git_sha: config.gitSha,
    release_datetime: config.releaseDatetime,
  };
}

function getOrCreateClientId(): string {
  try {
    if (typeof localStorage !== "undefined") {
      const existing = localStorage.getItem(CLIENT_ID_KEY);
      if (existing && existing.trim()) return existing.trim();
      const generated =
        typeof crypto !== "undefined" && "randomUUID" in crypto
          ? crypto.randomUUID()
          : `web-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 10)}`;
      localStorage.setItem(CLIENT_ID_KEY, generated);
      return generated;
    }
  } catch {
    // localStorage may be unavailable (private mode / jsdom)
  }
  return "web-anonymous";
}

async function doInitTelemetry(): Promise<void> {
  const config = getTelemetryConfig();
  if (!config.enabled) {
    return;
  }

  try {
    const [rumModule, logsModule] = await Promise.all([
      import("@openobserve/browser-rum"),
      import("@openobserve/browser-logs"),
    ]);
    const { openobserveRum } = rumModule;
    const { openobserveLogs } = logsModule;

    const baseConfig = {
      clientToken: config.token,
      site: config.site,
      organizationIdentifier: config.organizationIdentifier,
      apiVersion: config.apiVersion,
      service: config.service,
      env: config.env,
      version: config.version,
      insecureHTTP: config.insecureHTTP,
      sessionSampleRate: config.sessionSampleRate,
      telemetrySampleRate: config.telemetrySampleRate,
    };

    openobserveLogs.init({
      ...baseConfig,
      forwardErrorsToLogs: true,
    });

    openobserveRum.init({
      ...baseConfig,
      applicationId: config.applicationId,
      trackUserInteractions: true,
      trackResources: true,
      trackLongTasks: true,
      defaultPrivacyLevel: "mask-user-input",
      sessionReplaySampleRate: 0,
      allowedTracingUrls: typeof window !== "undefined" && window.location?.origin
        ? [window.location.origin]
        : [],
    });

    const context = buildGlobalContext(config);
    for (const [key, value] of Object.entries(context)) {
      openobserveRum.setGlobalContextProperty(key, value);
      openobserveLogs.setGlobalContextProperty(key, value);
    }

    const clientId = getOrCreateClientId();
    openobserveRum.setUser({
      id: clientId,
      client: "webui",
      server_host: context.server_host,
      serving_host: context.serving_host,
    });
    openobserveLogs.setUser({
      id: clientId,
      client: "webui",
      server_host: context.server_host,
      serving_host: context.serving_host,
    });

    rumApi = openobserveRum;
    logsApi = openobserveLogs;

    const queued = pendingActions;
    pendingActions = [];
    for (const action of queued) {
      rumApi.addAction(action.name, action.context);
    }
  } catch {
    // Telemetry must never break the app; silently disable on SDK load failure.
    rumApi = null;
    logsApi = null;
  }
}

/** Initializes RUM + browser logs once. No-op when disabled or token is empty. */
export function initTelemetry(): Promise<void> {
  if (!initPromise) {
    initPromise = doInitTelemetry();
  }
  return initPromise;
}

/** Emits an explicit `area:action` RUM action. Safe to call before/without telemetry. */
export function trackAction(
  name: string,
  context?: Record<string, unknown>,
): void {
  if (rumApi) {
    try {
      rumApi.addAction(name, context);
    } catch {
      // Never let telemetry break the player UI
    }
    return;
  }
  const config = getTelemetryConfig();
  if (config.enabled && pendingActions.length < MAX_PENDING_ACTIONS) {
    pendingActions.push({ name, context });
  }
}

/** Reports a handled error to the browser logs stream (`_rumlog`). */
export function trackError(
  message: string,
  context?: Record<string, unknown>,
): void {
  if (!logsApi) return;
  try {
    logsApi.logger.error(message, context);
  } catch {
    // Never let telemetry break the player UI
  }
}

/** Returns the current SDK session id when RUM is active. */
export function getTelemetrySessionId(): string | undefined {
  if (!rumApi) return undefined;
  try {
    return rumApi.getInternalContext()?.session_id;
  } catch {
    return undefined;
  }
}

/** Test-only reset of module state. */
export function resetTelemetryForTests(): void {
  initPromise = null;
  rumApi = null;
  logsApi = null;
  resolvedConfig = null;
  pendingActions = [];
}
