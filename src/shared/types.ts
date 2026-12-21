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
  responseKind: "subscription" | "other" | null;
  nodeCount: number | null;
  backendId: number | null;
  backendName: string | null;
  attemptCount: number;
  failover: boolean;
  attempts: AttemptRecord[];
  cacheStatus: string | null;
  routeRule: string | null;
  routeReason: string | null;
}

export interface AttemptRecord {
  backendId: number;
  backendName: string;
  status: number | null;
  latencyMs: number;
  outcome: string;
  error: string | null;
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
  failoverRequests: number;
  cacheHits: number;
  timeline: TimeBucket[];
  topDomains: TopItem[];
  topSubIds: TopItem[];
  topIps: TopItem[];
}

export interface LogStorageStats {
  totalLogs: number;
  oldestTs: number | null;
  newestTs: number | null;
  retentionDays: number;
  maxRows: number;
  cleanupIntervalSec: number;
  expiredLogs: number;
  overLimitLogs: number;
  databaseBytes: number;
}

export interface StorageTableStat {
  key: string;
  rows: number;
  bytes: number;
}

export interface StorageOverview {
  tables: StorageTableStat[];
  logicalBytes: number;
  dbFileBytes: number;
  walBytes: number;
  shmBytes: number;
  diskBytes: number;
  freeBytes: number;
  inMemory: boolean;
  logStorage: LogStorageStats;
  cacheEnabled: boolean;
  cacheEntries: number;
  cacheMaxEntries: number;
}

export type StorageCleanupTarget =
  | "requestLogs"
  | "auditLogs"
  | "ipGeoCache"
  | "subscriptionSnapshots"
  | "responseCache";

export interface TotpStatus {
  enabled: boolean;
}

export interface TotpSetup {
  secret: string;
  otpauthUri: string;
}

export interface StorageCleanupResult {
  clearedRequestLogs: number;
  clearedAuditLogs: number;
  clearedIpGeo: number;
  clearedSnapshots: number;
  purgedCacheEntries: number;
  reclaimedBytes: number;
  vacuumed: boolean;
  storage: StorageOverview;
}

export interface RuntimeSettings {
  rateLimitEnabled: boolean;
  rateLimitMax: number;
  rateLimitWindowSec: number;
  autoBanEnabled: boolean;
  autoBanThreshold: number;
  autoBanDurationMin: number;
  logRetentionDays: number;
  logMaxRows: number;
  subIdRateLimitEnabled: boolean;
  subIdRateLimitMax: number;
  subIdRateLimitWindowSec: number;
  trustProxy: boolean;
  trustedProxies: string;
  versionProvider: string;
  geoMode: "online" | "local" | "auto" | "off";
  geoLocalDbPath: string;
  snapshotEnabled: boolean;
  snapshotRetentionDays: number;
  snapshotMaxCount: number;
  snapshotMaxTotalMb: number;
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
  version?: string;
}

export interface BackendCapabilities {
  targets: string[];
  features: string[];
  verified: boolean;
  source: "manual" | "catalog" | "adapter" | "probe" | string;
}

export interface BackendUpsert {
  name?: string;
  url?: string;
  token?: string;
  weight?: number;
  enabled?: boolean;
  drain?: boolean;
  timeoutMs?: number;
  tags?: string;
  engine?: string;
  capabilities?: BackendCapabilities;
}

export interface BackendHourBucket {
  ts: number;
  requests: number;
  failures: number;
}

export interface BackendView {
  id: number;
  name: string;
  url: string;
  hasToken: boolean;
  weight: number;
  enabled: boolean;
  drain: boolean;
  timeoutMs: number | null;
  tags: string;
  engine: string;
  capabilities: BackendCapabilities;
  source: "manual" | "managed" | string;
  createdAt: number;
  updatedAt: number;
  online: boolean;
  circuit: "closed" | "open" | "half_open";
  version: string | null;
  probeLatencyMs: number | null;
  ewmaLatencyMs: number | null;
  consecutiveFailures: number;
  lastError: string | null;
  checkedAt: number | null;
  activeRequests: number;
  requests: number;
  successes: number;
  failures: number;
  failoversOut: number;
  failoversIn: number;
  hourly: BackendHourBucket[];
}

export interface PoolSummary {
  total: number;
  enabled: number;
  healthy: number;
  openCircuit: number;
  draining: number;
  activeRequests: number;
  strategy: string;
}

export interface RoutingSettings {
  strategy: "weighted_rr" | "least_latency" | "sticky";
  maxAttempts: number;
  attemptTimeoutMs: number;
  totalTimeoutMs: number;
  probeIntervalSec: number;
  failureThreshold: number;
  cooldownSec: number;
  stickyKey: "sub_id" | "url" | "ip";
  canaryBackendId: number | null;
  canaryPercent: number;
  cacheEnabled: boolean;
  cacheTtlSec: number;
  cacheMaxEntries: number;
  cacheMaxBodyBytes: number;
  cacheStaleIfError: boolean;
  capabilityFilterEnabled: boolean;
  rules: RoutingRule[];
}

export interface BackendListResponse {
  items: BackendView[];
  summary: PoolSummary;
  routing: RoutingSettings;
}

export interface CacheStats {
  enabled: boolean;
  entries: number;
  maxEntries: number;
  hits: number;
  misses: number;
  coalesced: number;
  staleHits: number;
  evictions: number;
}

export interface AlertSettingsView {
  configured: boolean;
  webhookUrl: string;
  webhookType: string;
  telegramChatId: string;
  cooldownSec: number;
}

export interface AlertSettingsInput {
  webhookUrl: string;
  webhookType: string;
  telegramChatId: string;
  cooldownSec: number;
}

export interface AuditLogRecord {
  id: number;
  ts: number;
  actor: string;
  ip: string;
  action: string;
  target: string;
  detail: string;
}

export interface SubscriptionSnapshotSummary {
  id: number;
  subKey: string;
  subId: string;
  subIds: string[];
  subDomain: string;
  target: string;
  contentType: string;
  statusCode: number;
  backendName: string | null;
  logId: number | null;
  sha256: string;
  originalBytes: number;
  storedBytes: number;
  encoding: string;
  nodeCount: number;
  parseStatus: "ok" | "partial" | "unsupported" | "error" | string;
  parserError: string | null;
  parserFormat: string;
  createdAt: number;
  lastSeenAt: number;
  seenCount: number;
}

export interface SubscriptionNode {
  name: string;
  protocol: string;
  server: string;
  port: number | null;
  detail: unknown;
}

export interface SubscriptionSnapshotDetail {
  snapshot: SubscriptionSnapshotSummary;
  nodes: SubscriptionNode[];
}

export interface SnapshotDiffSummary {
  added: number;
  removed: number;
  changed: number;
  unchanged: number;
}

export interface SnapshotNodeChange {
  name: string;
  fields: string[];
  before: SubscriptionNode;
  after: SubscriptionNode;
}

export interface SubscriptionSnapshotDiff {
  available: boolean;
  message: string;
  current: SubscriptionSnapshotSummary;
  base: SubscriptionSnapshotSummary | null;
  summary: SnapshotDiffSummary;
  added: SubscriptionNode[];
  removed: SubscriptionNode[];
  changed: SnapshotNodeChange[];
}

export interface SubscriptionInsight {
  subId: string;
  subUrls: string[];
  requests: number;
  nodeCount: number | null;
  latestLogId: number;
  firstSeen: number;
  lastSeen: number;
  upload: number | null;
  download: number | null;
  total: number | null;
  expire: number | null;
  domains: string[];
}

export interface IpGeoInfo {
  ip: string;
  country?: string;
  countryCode?: string;
  region?: string;
  city?: string;
  isp?: string;
  organization?: string;
  asn?: number;
  timezone?: string;
  postalCode?: string;
  special?: string;
  source?: string;
}

export interface BackendActionAllResult {
  backendId: number;
  backendName: string;
  url: string;
  ok: boolean;
  status: number;
  body: string;
}

export interface BackendActionOneResult {
  ok: boolean;
  status: number;
  body: string;
  backendId: number;
  backendName: string;
}


export interface QueryPairMatch {
  key: string;
  value: string;
}

export interface RoutingRuleMatch {
  targets: string[];
  pathPrefix: string;
  queryKeys: string[];
  queryContains: QueryPairMatch[];
  subIdContains: string;
  domainContains: string;
  userAgentContains: string;
}

export interface RoutingRuleAction {
  requireTarget: boolean;
  requireFeatures: string[];
  allowedBackends: number[];
  requiredTags: string[];
  allowUnconfigured: boolean;
  fallbackAny: boolean;
}

export interface RoutingRule {
  id: string;
  name: string;
  enabled: boolean;
  match: RoutingRuleMatch;
  action: RoutingRuleAction;
}

export interface RouteDemand {
  target: string;
  path: string;
  derivedFeatures: string[];
  queryKeys: string[];
  query: Record<string, string[]>;
  subId: string | null;
  domains: string[];
  userAgent: string;
}

export interface RouteSimulationCandidate {
  backendId: number;
  name: string;
  engine: string;
  enabled: boolean;
  drain: boolean;
  online: boolean;
  eligible: boolean;
  reasons: string[];
  capabilities: BackendCapabilities;
}

export interface RouteSimulationResult {
  demand: RouteDemand;
  matchedRule: RoutingRule | null;
  ruleFallback: boolean;
  selectedBackendId: number | null;
  selectedBackendName: string | null;
  candidates: RouteSimulationCandidate[];
}

export interface RouteSimulateRequest {
  target?: string;
  path?: string;
  query?: string;
  subId?: string;
  domain?: string;
  userAgent?: string;
}

export interface CatalogEngine {
  id: string;
  name: string;
  description: string;
  driver: string;
  engine: string;
  protocol: string;
  image: string;
  defaultPort: number;
  containerPort: number;
  healthPath: string;
  targets: string[];
  features: string[];
  multiInstance: boolean;
  editableCapabilities: boolean;
  requiresImage: boolean;
  docsUrl: string;
  tags: string[];
}

export interface AdapterProtocolInfo {
  version: number;
  convertEndpoint: string;
  capabilitiesEndpoint: string;
  healthEndpoint: string;
  actionEndpoint: string;
}

export interface ConverterCatalogResponse {
  engines: CatalogEngine[];
  drivers: string[];
  defaults: { dockerApiUrl: string; dockerNetwork: string; convertersDir: string };
  adapterProtocol: AdapterProtocolInfo;
  warnings: string[];
}

export interface ConverterSettingsView {
  dockerApiUrl: string;
  dockerNetwork: string;
  dockerConfigured: boolean;
  convertersDir: string;
  autoUpdateCheckIntervalSec: number;
}

export interface ConverterTestResult {
  ok: boolean;
  error?: string;
  apiVersion?: string;
  networks?: string[];
  resolvedNetwork?: string;
}

export interface DockerMountConfig {
  source: string;
  target: string;
  readOnly: boolean;
}

export interface DockerPortMappingConfig {
  hostIp: string;
  hostPort: number | null;
  containerPort: number;
  protocol: string;
}

export interface DockerExtraHostConfig {
  host: string;
  ip: string;
}

export interface DockerContainerConfig {
  network: string;
  mounts: DockerMountConfig[];
  ports: DockerPortMappingConfig[];
  dns: string[];
  extraHosts: DockerExtraHostConfig[];
  restartPolicy: string;
}

export interface ConverterNetworksResponse {
  ok: boolean;
  error?: string;
  networks: string[];
  resolvedNetwork?: string;
}

export interface ConverterInstanceView {
  id: number;
  name: string;
  engine: string;
  driver: string;
  status: "running" | "stopped" | "error" | "creating" | string;
  containerId: string;
  containerName: string;
  image: string;
  imageId: string;
  currentDigest: string;
  previousImage: string;
  previousDigest: string;
  port: number;
  dockerConfig: DockerContainerConfig;
  url: string;
  backendId: number | null;
  autoUpdate: boolean;
  updateIntervalSec: number;
  lastCheckedAt: number | null;
  lastUpdateAt: number | null;
  lastError: string;
  message: string;
  capabilities: BackendCapabilities;
  command: string;
  args: string[];
  envKeys: string[];
  binaryUrl: string;
  binaryPath: string;
  healthUrl: string;
  hasPreviousVersion: boolean;
  createdAt: number;
  updatedAt: number;
}

export interface ConverterListResponse {
  items: ConverterInstanceView[];
  settings: { dockerApiUrl: string; dockerNetwork: string; dockerConfigured: boolean };
  catalog: CatalogEngine[];
}

export interface InstallConverterInput {
  name: string;
  engine: string;
  driver?: "docker" | "process" | string;
  image?: string;
  port?: number;
  command?: string;
  args?: string[];
  env?: Record<string, string>;
  dockerConfig?: DockerContainerConfig;
  binaryUrl?: string;
  binarySha256?: string;
  healthUrl?: string;
  autoUpdate?: boolean;
  updateIntervalSec?: number;
  capabilities?: BackendCapabilities;
}

export interface BindConverterBackendInput {
  weight?: number;
  enabled?: boolean;
  drain?: boolean;
  timeoutMs?: number;
  tags?: string;
}

export interface BindConverterBackendResponse {
  ok: boolean;
  message?: string;
  alreadyLinked?: boolean;
  backendId?: number;
  backend?: BackendView;
  instance?: ConverterInstanceView;
}

export interface ConverterActionResponse {
  ok?: boolean;
  message?: string;
  error?: string;
  instance?: ConverterInstanceView;
  updateAvailable?: boolean;
  current?: string;
  latest?: string;
  updated?: boolean;
  from?: string;
  to?: string;
}

export interface ConverterLogsResponse {
  logs: string;
}

export interface AutoUpdateSweepResult {
  instanceId: number;
  name: string;
  updated: boolean;
  message: string;
}

export interface WeightSuggestionItem {
  backendId: number;
  name: string;
  currentWeight: number;
  suggestedWeight: number;
  requests: number;
  successes: number;
  failures: number;
  successRate: number;
  ewmaLatencyMs: number | null;
  circuit: string;
  online: boolean;
  enabled: boolean;
  drain: boolean;
  lowSample?: boolean;
  rationale: string;
}

export interface WeightSuggestionsResponse {
  generatedAt: number;
  items: WeightSuggestionItem[];
  notes: string[];
}
