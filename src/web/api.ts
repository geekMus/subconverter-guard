import type {
  AggProfileInput,
  AggProfileListResponse,
  AggProfileView,
  AggRefreshAllResponse,
  AggRefreshResult,
  AggSourceInput,
  AggSourceListResponse,
  AggSourceView,
  AlertSettingsInput,
  AlertSettingsView,
  AuthState,
  BackendListResponse,
  BackendStatus,
  BackendUpsert,
  BlacklistEntry,
  BlacklistInput,
  CacheStats,
  DashboardStats,
  AuditLogRecord,
  AutoUpdateSweepResult,
  BindConverterBackendInput,
  BindConverterBackendResponse,
  ConverterActionResponse,
  ConverterCatalogResponse,
  ConverterInstanceView,
  ConverterListResponse,
  ConverterLogsResponse,
  ConverterNetworksResponse,
  ConverterSettingsView,
  ConverterTaskDetail,
  ConverterTaskListResponse,
  ConverterTaskStartResponse,
  DockerContainerConfig,
  ConverterTestResult,
  InstallConverterInput,
  IpGeoInfo,
  LogStorageStats,
  NodeMaskStatus,
  NodeMaskTask,
  PaginatedResponse,
  RequestLogRecord,
  RoutingSettings,
  RuleProfileContent,
  RuleProfileDetail,
  RuleProfileInput,
  RuleProfileListResponse,
  RulePreviewResponse,
  RuleTestResponse,
  RuleValidateResponse,
  ShortLinkCreateInput,
  ShortLinkRecord,
  ShortLinkUpdateInput,
  RuntimeSettings,
  StorageCleanupResult,
  TotpSetup,
  TotpStatus,
  StorageCleanupTarget,
  StorageOverview,
  SubscriptionInsight,
  VersionCheckResponse,
  WeightSuggestionsResponse,
} from "@shared/types";
import { acceptLanguage, t } from "@shared/i18n";

export class ApiError extends Error {
  constructor(
    public readonly status: number,
    message: string,
    public readonly totpRequired: boolean = false,
  ) {
    super(message);
  }
}

async function request<T>(path: string, init?: RequestInit): Promise<T> {
  const headers = new Headers(init?.headers);
  if (!headers.has("accept-language")) headers.set("accept-language", acceptLanguage());
  if (init?.body != null && !headers.has("content-type")) {
    headers.set("content-type", "application/json");
  }
  const res = await fetch(path, {
    ...init,
    credentials: "same-origin",
    headers,
  });

  if (!res.ok) {
    let message = t("请求失败（状态码 {status}）", { status: res.status });
    let totpRequired = false;
    try {
      const data = (await res.json()) as { error?: string; totpRequired?: boolean };
      if (data.error) message = data.error;
      totpRequired = data.totpRequired === true;
    } catch {
      // fallback to status code
    }
    const credentialCheck = path === "/api/admin/login" || path === "/api/admin/password";
    if (res.status === 401 && !credentialCheck && typeof window !== "undefined") {
      window.dispatchEvent(new Event("sg-auth-expired"));
    }
    throw new ApiError(res.status, message, totpRequired);
  }

  return (await res.json()) as T;
}

export interface LogQueryParams {
  ip?: string;
  subId?: string;
  url?: string;
  domain?: string;
  target?: string;
  action?: string;
  backendId?: number;
  from?: number;
  to?: number;
  q?: string;
  page?: number;
  pageSize?: number;
}

function buildLogQuery(params: LogQueryParams): string {
  const search = new URLSearchParams();
  for (const [k, v] of Object.entries(params)) {
    if (v !== undefined && v !== null && String(v).trim() !== "") {
      search.set(k, String(v).trim());
    }
  }
  const qs = search.toString();
  return qs ? `?${qs}` : "";
}

export const api = {
  me: () => request<AuthState>("/api/admin/me"),
  login: (password: string, remember = false, totp?: string) =>
    request<AuthState>("/api/admin/login", {
      method: "POST",
      body: JSON.stringify({
        password,
        remember,
        ...(totp ? { totp } : {}),
      }),
    }),
  logout: () =>
    request<{ ok: boolean }>("/api/admin/logout", {
      method: "POST",
    }),
  changePassword: (currentPassword: string, newPassword: string) =>
    request<{ ok: boolean; expiresAt: number }>("/api/admin/password", {
      method: "PUT",
      body: JSON.stringify({ currentPassword, newPassword }),
    }),

  stats: (hours = 24) => request<DashboardStats>(`/api/admin/stats?hours=${hours}`),

  logs: (params: LogQueryParams) =>
    request<PaginatedResponse<RequestLogRecord>>(`/api/admin/logs${buildLogQuery(params)}`),
  logDetail: (id: number) => request<RequestLogRecord>(`/api/admin/logs/${id}`),
  logStorage: () => request<LogStorageStats>("/api/admin/logs/storage"),
  exportLogsUrl: (params: LogQueryParams, format: "csv" | "json") => {
    const search = new URLSearchParams();
    for (const [k, v] of Object.entries(params)) {
      if (v !== undefined && v !== null && String(v).trim() !== "") {
        search.set(k, String(v).trim());
      }
    }
    search.set("format", format);
    return `/api/admin/logs/export?${search.toString()}`;
  },
  pruneLogs: (olderThanDays?: number) =>
    request<{ deleted: number }>(
      olderThanDays !== undefined ? `/api/admin/logs?olderThanDays=${olderThanDays}` : "/api/admin/logs",
      { method: "DELETE" },
    ),

  storageOverview: () => request<StorageOverview>("/api/admin/storage"),
  cleanupStorage: (targets: StorageCleanupTarget[]) =>
    request<StorageCleanupResult>("/api/admin/storage/cleanup", {
      method: "POST",
      body: JSON.stringify({ targets }),
    }),

  blacklist: (type?: string) =>
    request<BlacklistEntry[]>(
      type && type !== "all" ? `/api/admin/blacklist?type=${encodeURIComponent(type)}` : "/api/admin/blacklist",
    ),
  addBlacklist: (input: BlacklistInput) =>
    request<BlacklistEntry>("/api/admin/blacklist", {
      method: "POST",
      body: JSON.stringify(input),
    }),
  updateBlacklist: (
    id: number,
    patch: Partial<{ reason: string; enabled: boolean; expiresAt: number | null; pattern: string }>,
  ) =>
    request<BlacklistEntry>(`/api/admin/blacklist/${id}`, {
      method: "PATCH",
      body: JSON.stringify(patch),
    }),
  deleteBlacklist: (id: number) =>
    request<{ ok: boolean }>(`/api/admin/blacklist/${id}`, {
      method: "DELETE",
    }),

  shortLinks: (params: { query?: string; status?: string; page?: number; pageSize?: number } = {}) => {
    const search = new URLSearchParams();
    if (params.query?.trim()) search.set("query", params.query.trim());
    if (params.status) search.set("status", params.status);
    if (params.page) search.set("page", String(params.page));
    if (params.pageSize) search.set("pageSize", String(params.pageSize));
    const qs = search.toString();
    return request<PaginatedResponse<ShortLinkRecord>>(`/api/admin/short-links${qs ? `?${qs}` : ""}`);
  },
  createShortLink: (input: ShortLinkCreateInput) =>
    request<ShortLinkRecord>("/api/admin/short-links", {
      method: "POST",
      body: JSON.stringify(input),
    }),
  updateShortLink: (id: number, patch: ShortLinkUpdateInput) =>
    request<ShortLinkRecord>(`/api/admin/short-links/${id}`, {
      method: "PATCH",
      body: JSON.stringify(patch),
    }),
  deleteShortLink: (id: number) =>
    request<{ ok: boolean }>(`/api/admin/short-links/${id}`, { method: "DELETE" }),

  nodeMaskStatus: () => request<NodeMaskStatus>("/api/admin/node-mask/status"),
  nodeMaskTask: (id: number) => request<NodeMaskTask>(`/api/admin/node-mask/tasks/${id}`),

  getSettings: () => request<RuntimeSettings>("/api/admin/settings"),
  saveSettings: (settings: RuntimeSettings) =>
    request<RuntimeSettings>("/api/admin/settings", {
      method: "PUT",
      body: JSON.stringify(settings),
    }),

  totpStatus: () => request<TotpStatus>("/api/admin/security/totp"),
  totpSetup: () => request<TotpSetup>("/api/admin/security/totp/setup", { method: "POST" }),
  totpEnable: (code: string) =>
    request<{ ok: boolean; enabled: boolean }>("/api/admin/security/totp/enable", {
      method: "POST",
      body: JSON.stringify({ code }),
    }),
  totpDisable: (currentPassword: string, code: string) =>
    request<{ ok: boolean; enabled: boolean }>("/api/admin/security/totp/disable", {
      method: "POST",
      body: JSON.stringify({ currentPassword, code }),
    }),

  // Legacy single-backend status endpoint (kept for backwards compatibility).
  backendStatus: () => request<BackendStatus>("/api/admin/backend/status"),

  // Multi-backend pool management.
  backends: () => request<BackendListResponse>("/api/admin/backends"),
  createBackend: (input: BackendUpsert) =>
    request<{ ok: boolean; backend: import("@shared/types").BackendView }>("/api/admin/backends", {
      method: "POST",
      body: JSON.stringify(input),
    }),
  updateBackend: (id: number, patch: BackendUpsert) =>
    request<{ ok: boolean; backend: import("@shared/types").BackendView }>(`/api/admin/backends/${id}`, {
      method: "PATCH",
      body: JSON.stringify(patch),
    }),
  deleteBackend: (id: number) =>
    request<{ ok: boolean }>(`/api/admin/backends/${id}`, { method: "DELETE" }),
  probeBackend: (id: number) =>
    request<{
      ok: boolean;
      version?: string;
      latencyMs?: number;
      error?: string;
      backend?: import("@shared/types").BackendView;
    }>(`/api/admin/backends/${id}/probe`, { method: "POST" }),
  getRouting: () => request<RoutingSettings>("/api/admin/routing"),
  saveRouting: (routing: RoutingSettings) =>
    request<RoutingSettings>("/api/admin/routing", {
      method: "PUT",
      body: JSON.stringify(routing),
    }),

  getCache: () => request<CacheStats>("/api/admin/cache"),
  purgeCache: () => request<{ ok: boolean; purged: number }>("/api/admin/cache", { method: "DELETE" }),

  audit: (page = 1, pageSize = 20) =>
    request<PaginatedResponse<AuditLogRecord>>(`/api/admin/audit?page=${page}&pageSize=${pageSize}`),

  subscriptions: (hours = 24 * 30, limit = 100) =>
    request<SubscriptionInsight[]>(`/api/admin/subscriptions?hours=${hours}&limit=${limit}`),

  auditExportUrl: (format: "csv" | "json") => `/api/admin/audit/export?format=${format}`,
  subscriptionsExportUrl: (params: { hours: number; limit?: number; format: "csv" | "json" }) => {
    const search = new URLSearchParams();
    search.set("hours", String(params.hours));
    search.set("limit", String(params.limit ?? 500));
    search.set("format", params.format);
    return `/api/admin/subscriptions/export?${search.toString()}`;
  },

  ipGeo: (ips: string[]) =>
    request<{ items: IpGeoInfo[] }>(
      `/api/admin/ip-geo?ips=${encodeURIComponent(ips.join(","))}`,
    ),

  exportConfig: (includeSecrets = false) =>
    request<Record<string, unknown>>(
      `/api/admin/config/export${includeSecrets ? "?includeSecrets=true" : ""}`,
    ),
  importConfig: (config: unknown) =>
    request<{ ok: boolean; importedBackends: number; alertsImported?: boolean }>("/api/admin/config/import", {
      method: "POST",
      body: JSON.stringify(config),
    }),

  alertSettings: () => request<AlertSettingsView>("/api/admin/alerts/settings"),
  saveAlertSettings: (input: AlertSettingsInput) =>
    request<AlertSettingsView>("/api/admin/alerts/settings", {
      method: "PUT",
      body: JSON.stringify(input),
    }),
  testAlert: () =>
    request<{ ok: boolean; status?: number; body?: string; error?: string }>("/api/admin/alerts/test", {
      method: "POST",
    }),

  weightSuggestions: () => request<WeightSuggestionsResponse>("/api/admin/backends/weight-suggestions"),

  // Managed converters (Docker only) and Docker settings.
  checkVersion: () => request<VersionCheckResponse>("/api/admin/version/check"),
  converterCatalog: () => request<ConverterCatalogResponse>("/api/admin/converters/catalog"),
  converters: () => request<ConverterListResponse>("/api/admin/converters"),
  converterSettings: () => request<ConverterSettingsView>("/api/admin/converters/settings"),
  saveConverterSettings: (payload: { dockerApiUrl: string; dockerNetwork: string }) =>
    request<{
      ok: boolean;
      dockerApiUrl: string;
      dockerNetwork: string;
      dockerConfigured: boolean;
      dockerApiUrlSource?: string;
      detectedDockerApiUrl?: string;
    }>(
      "/api/admin/converters/settings",
      { method: "PUT", body: JSON.stringify(payload) },
    ),
  testConverterSettings: (payload: { dockerApiUrl?: string; dockerNetwork?: string }) =>
    request<ConverterTestResult>("/api/admin/converters/settings/test", {
      method: "POST",
      body: JSON.stringify(payload),
    }),
  converterDockerNetworks: () =>
    request<ConverterNetworksResponse>("/api/admin/converters/docker/networks"),
  installConverter: (payload: InstallConverterInput) =>
    request<{ ok: boolean; instance: ConverterInstanceView; error?: string }>("/api/admin/converters", {
      method: "POST",
      body: JSON.stringify(payload),
    }),
  converter: (id: number) =>
    request<{ instance: ConverterInstanceView }>(`/api/admin/converters/${id}`),
  bindConverterBackend: (id: number, payload: BindConverterBackendInput) =>
    request<BindConverterBackendResponse>(`/api/admin/converters/${id}/bind-backend`, {
      method: "POST",
      body: JSON.stringify(payload),
    }),
  patchConverter: (
    id: number,
    patch: { autoUpdate?: boolean; updateIntervalSec?: number; dockerConfig?: DockerContainerConfig },
  ) =>
    request<{ ok: boolean; message?: string; instance: ConverterInstanceView }>(`/api/admin/converters/${id}`, {
      method: "PATCH",
      body: JSON.stringify(patch),
    }),
  deleteConverter: (id: number) =>
    request<{ ok: boolean; message: string }>(`/api/admin/converters/${id}`, { method: "DELETE" }),
  startConverter: (id: number) =>
    request<ConverterActionResponse>(`/api/admin/converters/${id}/start`, { method: "POST" }),
  stopConverter: (id: number) =>
    request<ConverterActionResponse>(`/api/admin/converters/${id}/stop`, { method: "POST" }),
  restartConverter: (id: number) =>
    request<ConverterActionResponse>(`/api/admin/converters/${id}/restart`, { method: "POST" }),
  checkConverterUpdate: (id: number) =>
    request<ConverterActionResponse>(`/api/admin/converters/${id}/check-update`, { method: "POST" }),
  updateConverter: (id: number) =>
    request<ConverterActionResponse>(`/api/admin/converters/${id}/update`, {
      method: "POST",
    }),
  rollbackConverter: (id: number) =>
    request<ConverterActionResponse>(`/api/admin/converters/${id}/rollback`, { method: "POST" }),
  converterLogs: (id: number, tail = 200) =>
    request<ConverterLogsResponse>(`/api/admin/converters/${id}/logs?tail=${tail}`),
  runConverterAutoUpdate: () =>
    request<{ ok: boolean; results: AutoUpdateSweepResult[] }>("/api/admin/converters/auto-update/run", {
      method: "POST",
    }),
  converterTasks: () => request<ConverterTaskListResponse>("/api/admin/converters/tasks"),
  converterTask: (taskId: number) =>
    request<{ task: ConverterTaskDetail }>(`/api/admin/converters/tasks/${taskId}`),
  installConverterAsync: (payload: InstallConverterInput) =>
    request<ConverterTaskStartResponse>("/api/admin/converters?async=1", {
      method: "POST",
      body: JSON.stringify(payload),
    }),
  patchConverterAsync: (
    id: number,
    patch: { autoUpdate?: boolean; updateIntervalSec?: number; dockerConfig?: DockerContainerConfig },
  ) =>
    request<ConverterTaskStartResponse>(`/api/admin/converters/${id}?async=1`, {
      method: "PATCH",
      body: JSON.stringify(patch),
    }),
  deleteConverterAsync: (id: number) =>
    request<ConverterTaskStartResponse>(`/api/admin/converters/${id}?async=1`, {
      method: "DELETE",
    }),
  startConverterAsync: (id: number) =>
    request<ConverterTaskStartResponse>(`/api/admin/converters/${id}/start?async=1`, {
      method: "POST",
    }),
  stopConverterAsync: (id: number) =>
    request<ConverterTaskStartResponse>(`/api/admin/converters/${id}/stop?async=1`, {
      method: "POST",
    }),
  restartConverterAsync: (id: number) =>
    request<ConverterTaskStartResponse>(`/api/admin/converters/${id}/restart?async=1`, {
      method: "POST",
    }),
  checkConverterUpdateAsync: (id: number) =>
    request<ConverterTaskStartResponse>(`/api/admin/converters/${id}/check-update?async=1`, {
      method: "POST",
    }),
  updateConverterAsync: (id: number) =>
    request<ConverterTaskStartResponse>(`/api/admin/converters/${id}/update?async=1`, {
      method: "POST",
    }),
  rollbackConverterAsync: (id: number) =>
    request<ConverterTaskStartResponse>(`/api/admin/converters/${id}/rollback?async=1`, {
      method: "POST",
    }),
  runConverterAutoUpdateAsync: () =>
    request<ConverterTaskStartResponse>("/api/admin/converters/auto-update/run?async=1", {
      method: "POST",
    }),
  aggSources: () => request<AggSourceListResponse>("/api/admin/aggregation/sources"),
  createAggSource: (payload: AggSourceInput) =>
    request<AggSourceView>("/api/admin/aggregation/sources", {
      method: "POST",
      body: JSON.stringify(payload),
    }),
  updateAggSource: (id: number, payload: AggSourceInput) =>
    request<AggSourceView>(`/api/admin/aggregation/sources/${id}`, {
      method: "PATCH",
      body: JSON.stringify(payload),
    }),
  deleteAggSource: (id: number) =>
    request<{ ok: boolean }>(`/api/admin/aggregation/sources/${id}`, { method: "DELETE" }),
  refreshAggSource: (id: number) =>
    request<AggRefreshResult>(`/api/admin/aggregation/sources/${id}/refresh`, {
      method: "POST",
    }),
  refreshAllAggSources: () =>
    request<AggRefreshAllResponse>("/api/admin/aggregation/sources/refresh", {
      method: "POST",
    }),
  aggProfiles: () => request<AggProfileListResponse>("/api/admin/aggregation/profiles"),
  createAggProfile: (payload: AggProfileInput) =>
    request<AggProfileView>("/api/admin/aggregation/profiles", {
      method: "POST",
      body: JSON.stringify(payload),
    }),
  updateAggProfile: (id: number, payload: AggProfileInput) =>
    request<AggProfileView>(`/api/admin/aggregation/profiles/${id}`, {
      method: "PATCH",
      body: JSON.stringify(payload),
    }),
  deleteAggProfile: (id: number) =>
    request<{ ok: boolean }>(`/api/admin/aggregation/profiles/${id}`, { method: "DELETE" }),
  resetAggProfileToken: (id: number) =>
    request<AggProfileView>(`/api/admin/aggregation/profiles/${id}/reset-token`, {
      method: "POST",
    }),
  ruleProfiles: () => request<RuleProfileListResponse>("/api/admin/rules"),
  createRuleProfile: (payload: RuleProfileInput) =>
    request<RuleProfileDetail>("/api/admin/rules", {
      method: "POST",
      body: JSON.stringify(payload),
    }),
  ruleProfile: (id: number) => request<RuleProfileDetail>(`/api/admin/rules/${id}`),
  updateRuleProfile: (id: number, payload: RuleProfileInput) =>
    request<RuleProfileDetail>(`/api/admin/rules/${id}`, {
      method: "PUT",
      body: JSON.stringify(payload),
    }),
  deleteRuleProfile: (id: number) =>
    request<{ ok: boolean }>(`/api/admin/rules/${id}`, { method: "DELETE" }),
  publishRuleProfile: (id: number) =>
    request<RuleProfileDetail>(`/api/admin/rules/${id}/publish`, { method: "POST" }),
  unpublishRuleProfile: (id: number) =>
    request<RuleProfileDetail>(`/api/admin/rules/${id}/unpublish`, { method: "POST" }),
  resetRuleProfileToken: (id: number) =>
    request<RuleProfileDetail>(`/api/admin/rules/${id}/reset-token`, { method: "POST" }),
  validateRuleProfile: (payload: { name?: string; description?: string; content: RuleProfileContent }) =>
    request<RuleValidateResponse>("/api/admin/rules/validate", {
      method: "POST",
      body: JSON.stringify(payload),
    }),
  previewRuleProfile: (payload: {
    name?: string;
    revision?: number;
    format: "ini" | "yaml" | "list";
    content: RuleProfileContent;
  }) =>
    request<RulePreviewResponse>("/api/admin/rules/preview", {
      method: "POST",
      body: JSON.stringify(payload),
    }),
  testRuleProfile: (payload: { content: RuleProfileContent; value: string }) =>
    request<RuleTestResponse>("/api/admin/rules/test", {
      method: "POST",
      body: JSON.stringify(payload),
    }),
  importRuleProfile: (payload: unknown) =>
    request<RuleProfileDetail>("/api/admin/rules/import", {
      method: "POST",
      body: JSON.stringify(payload),
    }),
  exportRuleProfile: async (
    id: number,
    format: "json" | "ini" | "yaml" | "list",
    source: "draft" | "published" = "draft",
  ) => {
    const res = await fetch(`/api/admin/rules/${id}/export?format=${format}&source=${source}`, {
      credentials: "same-origin",
      headers: { "accept-language": acceptLanguage() },
    });
    if (!res.ok) {
      let message = t("请求失败（状态码 {status}）", { status: res.status });
      try {
        const data = (await res.json()) as { error?: string };
        if (data.error) message = data.error;
      } catch {
        // fallback to status code
      }
      throw new ApiError(res.status, message);
    }
    const disposition = res.headers.get("content-disposition") ?? "";
    const match = /filename="?([^";]+)"?/i.exec(disposition);
    const fallback = `rule-profile-${id}.${format}`;
    return { blob: await res.blob(), filename: match?.[1] ?? fallback };
  },
};
