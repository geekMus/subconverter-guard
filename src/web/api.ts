import type {
  AuthState,
  BackendAction,
  BackendStatus,
  BlacklistEntry,
  BlacklistInput,
  DashboardStats,
  PaginatedResponse,
  RequestLogRecord,
  RuntimeSettings,
} from "@shared/types";

export class ApiError extends Error {
  constructor(
    public readonly status: number,
    message: string,
  ) {
    super(message);
  }
}

async function request<T>(path: string, init?: RequestInit): Promise<T> {
  const res = await fetch(path, {
    credentials: "same-origin",
    headers: {
      ...(init?.body ? { "content-type": "application/json" } : {}),
      ...init?.headers,
    },
    ...init,
  });

  if (!res.ok) {
    let message = `HTTP ${res.status}`;
    try {
      const data = (await res.json()) as { error?: string };
      if (data.error) message = data.error;
    } catch {
      // fallback to status code
    }
    throw new ApiError(res.status, message);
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
  login: (token: string) =>
    request<AuthState>("/api/admin/login", {
      method: "POST",
      body: JSON.stringify({ token }),
    }),
  logout: () =>
    request<{ ok: boolean }>("/api/admin/logout", {
      method: "POST",
    }),

  stats: (hours = 24) => request<DashboardStats>(`/api/admin/stats?hours=${hours}`),

  logs: (params: LogQueryParams) =>
    request<PaginatedResponse<RequestLogRecord>>(`/api/admin/logs${buildLogQuery(params)}`),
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

  getSettings: () => request<RuntimeSettings>("/api/admin/settings"),
  saveSettings: (settings: RuntimeSettings) =>
    request<RuntimeSettings>("/api/admin/settings", {
      method: "PUT",
      body: JSON.stringify(settings),
    }),

  backendStatus: () => request<BackendStatus>("/api/admin/backend/status"),
  backendAction: (action: BackendAction) =>
    request<{ ok: boolean; status: number; body: string }>("/api/admin/backend/action", {
      method: "POST",
      body: JSON.stringify({ action }),
    }),
};
