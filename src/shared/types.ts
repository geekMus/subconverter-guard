export type BlacklistType = "ip" | "cidr" | "domain" | "url" | "sub_id" | "ua";

export type RequestAction = "allow" | "block" | "ratelimit" | "error";

export type BackendAction = "readconf" | "refreshrules" | "flushcache";

export interface SubscriptionUserInfo {
  upload?: number;
  download?: number;
  total?: number;
  expire?: number;
  raw: string;
}

export interface RequestLogRecord {
  id: number;
  ts: number;
  clientIp: string;
  userAgent: string;
  method: string;
  path: string;
  queryRaw: string;
  target: string;
  configUrl: string;
  subUrls: string[];
  subDomains: string[];
  subIds: string[];
  statusCode: number;
  upstreamStatus: number | null;
  latencyMs: number;
  responseBytes: number;
  action: RequestAction;
  matchedRuleId: number | null;
  matchedRuleType: BlacklistType | null;
  matchedRuleValue: string | null;
  errorMessage: string | null;
  userinfo: SubscriptionUserInfo | null;
}

export interface BlacklistEntry {
  id: number;
  type: BlacklistType;
  pattern: string;
  reason: string;
  enabled: boolean;
  hitCount: number;
  lastHitAt: number | null;
  expiresAt: number | null;
  createdBy: "manual" | "auto";
  createdAt: number;
}

export interface BlacklistInput {
  type: BlacklistType;
  pattern: string;
  reason?: string;
  enabled?: boolean;
  expiresInMinutes?: number | null;
  expiresAt?: number | null;
}

export interface TimeBucket {
  bucketTs: number;
  label: string;
  total: number;
  blocked: number;
  errors: number;
}

export interface TopItem {
  value: string;
  count: number;
}

export interface DashboardStats {
  windowHours: number;
  totalRequests: number;
  todayRequests: number;
  blockedRequests: number;
  ratelimitedRequests: number;
  errorRequests: number;
  uniqueIps: number;
  activeBlacklistRules: number;
  avgLatencyMs: number;
  timeline: TimeBucket[];
  topDomains: TopItem[];
  topSubIds: TopItem[];
  topIps: TopItem[];
  topTargets: TopItem[];
}

export interface RuntimeSettings {
  rateLimitEnabled: boolean;
  rateLimitMax: number;
  rateLimitWindowSec: number;
  autoBanEnabled: boolean;
  autoBanThreshold: number;
  autoBanDurationMin: number;
  logRetentionDays: number;
  subIdParams: string[];
  subIdRegex: string;
}

export interface BackendStatus {
  online: boolean;
  upstreamUrl: string;
  version: string | null;
  latencyMs: number | null;
  hasUpstreamToken: boolean;
  error: string | null;
  checkedAt: number;
}

export interface PaginatedResponse<T> {
  items: T[];
  total: number;
  page: number;
  pageSize: number;
}

export interface AuthState {
  authenticated: boolean;
  authRequired: boolean;
  expiresAt: number | null;
}
