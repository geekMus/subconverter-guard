import type {
  AggProfileInput,
  AggProfileListResponse,
  AggProfileLogsResponse,
  AggProfileNodesResponse,
  AggProfilePreviewResponse,
  AggProfileStatsResponse,
  AggProfileView,
  AggRefreshAllResponse,
  AggRefreshResult,
  AggSourceInput,
  AggSourceListResponse,
  AggSourceNodesResponse,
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
  RegionDiagnosticEntry,
  RequestLogRecord,
  RuleDetail,
  RuleDraftInput,
  RuleInspection,
  RuleParseResponse,
  RulePostprocessProfile,
  RulePreview,
  RuleSourceOption,
  RuleSpec,
  RuleSummary,
  RuleValidation,
  RoutingSettings,
  ShortLinkCreateInput,
  ShortLinkRecord,
  ShortLinkUpdateInput,
  ProxyCheckRequest,
  ProxyCheckResult,
  RuntimeSettings,
  StorageCleanupResult,
  TotpSetup,
  TotpStatus,
  StorageCleanupTarget,
  StorageOverview,
  StarDeviceStart,
  StarGateStatus,
  StarPollResult,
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
  fetchRemoteConfigImport: (url: string) =>
    request<{ text: string }>("/api/admin/settings/remote-config-import", {
      method: "POST",
      body: JSON.stringify({ url }),
    }),

  // GitHub Star 验证（Device Flow）：状态、设备码、轮询与解除。
  starStatus: () => request<StarGateStatus>("/api/admin/star/status"),
  starDeviceStart: () =>
    request<StarDeviceStart>("/api/admin/star/device/start", { method: "POST" }),
  starDevicePoll: (flowId: string) =>
    request<StarPollResult>("/api/admin/star/device/poll", {
      method: "POST",
      body: JSON.stringify({ flowId }),
    }),
  starRefresh: () => request<StarGateStatus>("/api/admin/star/refresh", { method: "POST" }),
  starReset: () => request<StarGateStatus>("/api/admin/star/reset", { method: "POST" }),
  setSubscriptionUrlMask: (masked: boolean) =>
    request<{ masked: boolean; effectiveMasked: boolean }>("/api/admin/subscription-url-mask", {
      method: "PUT",
      body: JSON.stringify({ masked }),
    }),
  checkProxy: (payload: ProxyCheckRequest) =>
    request<ProxyCheckResult>("/api/admin/network/proxy-check", {
      method: "POST",
      body: JSON.stringify(payload),
    }),
  regionDiagnostics: () =>
    request<{ entries: RegionDiagnosticEntry[] }>("/api/admin/region-diagnostics"),
  rulePostprocessDefaults: () =>
    request<{ defaults: RulePostprocessProfile }>("/api/admin/rule-postprocess/defaults"),
  ruleSources: () =>
    request<{ sources: RuleSourceOption[]; defaultGroup?: string }>("/api/admin/rules/sources"),
  parseRuleSource: (body: {
    kind: string;
    label?: string;
    group?: string;
    url?: string;
    builtinId?: string;
    content?: string;
  }) =>
    request<RuleParseResponse>("/api/admin/rules/parse", {
      method: "POST",
      body: JSON.stringify(body),
    }),
  validateRule: (body: {
    name?: string;
    spec: RuleSpec;
    profile: RulePostprocessProfile;
    routeTest?: string;
  }) =>
    request<RuleValidation>("/api/admin/rules/validate", {
      method: "POST",
      body: JSON.stringify(body),
    }),
  previewRule: (body: {
    name?: string;
    spec: RuleSpec;
    profile: RulePostprocessProfile;
    routeTest?: string;
  }) =>
    request<RulePreview>("/api/admin/rules/preview", {
      method: "POST",
      body: JSON.stringify(body),
    }),
  rules: () => request<{ rules: RuleSummary[] }>("/api/admin/rules"),
  ruleDetail: (id: string) =>
    request<RuleDetail>(`/api/admin/rules/${encodeURIComponent(id)}`),
  createRule: (input: RuleDraftInput) =>
    request<RuleDetail>("/api/admin/rules", {
      method: "POST",
      body: JSON.stringify(input),
    }),
  updateRule: (id: string, input: RuleDraftInput) =>
    request<RuleDetail>(`/api/admin/rules/${encodeURIComponent(id)}`, {
      method: "PUT",
      body: JSON.stringify(input),
    }),
  publishRule: (
    id: string,
    input: {
      name?: string;
      description?: string;
      group?: string;
      addToPublicConfig?: boolean;
    },
  ) =>
    request<RuleDetail>(`/api/admin/rules/${encodeURIComponent(id)}/publish`, {
      method: "POST",
      body: JSON.stringify(input),
    }),
  addRulePublicConfig: (id: string, input: { group?: string; label?: string }) =>
    request<RuleDetail>(`/api/admin/rules/${encodeURIComponent(id)}/public-config`, {
      method: "POST",
      body: JSON.stringify(input),
    }),
  removeRulePublicConfig: (id: string) =>
    request<{ ok: boolean; removed: number }>(
      `/api/admin/rules/${encodeURIComponent(id)}/public-config`,
      { method: "DELETE" },
    ),
  restorePresetRule: () =>
    request<import("@shared/types").RuleDetail>("/api/admin/rules/restore-preset", {
      method: "POST",
    }),
  deleteRule: (id: string) =>
    request<{ ok: boolean; removedPublicEntries: number }>(
      `/api/admin/rules/${encodeURIComponent(id)}`,
      { method: "DELETE" },
    ),
  inspectRule: (input: { ruleId?: string; url?: string; content?: string; name?: string }) =>
    request<RuleInspection>("/api/admin/rules/inspect", {
      method: "POST",
      body: JSON.stringify(input),
    }),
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
  refreshAllAggSources: (sourceIds?: number[]) =>
    request<AggRefreshAllResponse>("/api/admin/aggregation/sources/refresh", {
      method: "POST",
      ...(sourceIds && sourceIds.length > 0 ? { body: JSON.stringify({ sourceIds }) } : {}),
    }),
  aggSourceNodes: (id: number) =>
    request<AggSourceNodesResponse>(`/api/admin/aggregation/sources/${id}/nodes`),
  reorderAggSources: (ids: number[]) =>
    request<{ ok: boolean }>("/api/admin/aggregation/sources/reorder", {
      method: "PUT",
      body: JSON.stringify({ ids }),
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
  aggProfileNodes: (id: number) =>
    request<AggProfileNodesResponse>(`/api/admin/aggregation/profiles/${id}/nodes`),
  aggProfileStats: (id: number) =>
    request<AggProfileStatsResponse>(`/api/admin/aggregation/profiles/${id}/stats`),
  aggProfileLogs: (
    id: number,
    params: { page?: number; pageSize?: number; via?: string; query?: string } = {},
  ) => {
    const qs = new URLSearchParams();
    if (params.page) qs.set("page", String(params.page));
    if (params.pageSize) qs.set("pageSize", String(params.pageSize));
    if (params.via) qs.set("via", params.via);
    if (params.query) qs.set("query", params.query);
    const suffix = qs.toString() ? `?${qs.toString()}` : "";
    return request<AggProfileLogsResponse>(`/api/admin/aggregation/profiles/${id}/logs${suffix}`);
  },
  clearAggProfileLogs: (id: number) =>
    request<{ ok: boolean; deleted: number }>(`/api/admin/aggregation/profiles/${id}/logs`, {
      method: "DELETE",
    }),
  clearAggProfileShortLinks: (id: number) =>
    request<{ ok: boolean; deleted: number }>(
      `/api/admin/aggregation/profiles/${id}/short-links`,
      { method: "DELETE" },
    ),
  previewAggProfile: (payload: AggProfileInput) =>
    request<AggProfilePreviewResponse>("/api/admin/aggregation/profiles/preview", {
      method: "POST",
      body: JSON.stringify(payload),
    }),
  reorderAggProfiles: (ids: number[]) =>
    request<{ ok: boolean }>("/api/admin/aggregation/profiles/reorder", {
      method: "PUT",
      body: JSON.stringify({ ids }),
    }),
};
