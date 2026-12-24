export type BlacklistType = "ip" | "cidr" | "domain" | "url" | "sub_id" | "ua";

export type RequestAction = "allow" | "block" | "ratelimit" | "error";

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
  requestUrl: string;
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
  shortCode: string | null;
  resolvedUrl: string | null;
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
  purgedCacheEntries: number;
  reclaimedBytes: number;
  vacuumed: boolean;
  storage: StorageOverview;
}

export interface RemoteConfigTag {
  text: string;
  color: string;
}

export interface RemoteConfigItem {
  group: string;
  label: string;
  url: string;
  tags?: RemoteConfigTag[];
  /** Explicit public-page default; falls back to the first entry when none is flagged. */
  isDefault?: boolean;
}

export interface RemoteConfigOption {
  label: string;
  value: string;
  tags?: RemoteConfigTag[];
}

export interface RemoteConfigGroup {
  label: string;
  options: RemoteConfigOption[];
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
  brandName: string;
  brandIcon: string;
  geoMode: "online" | "local" | "auto" | "off";
  geoLocalDbPath: string;
  shortLinkEnabled: boolean;
  shortLinkDefaultTtlDays: number;
  shortLinkSlidingRenewal: boolean;
  shortLinkPublicBaseUrl: string;
  shortLinkCreatePerMinute: number;
  publicPageEnabled: boolean;
  publicConvertEnabled: boolean;
  publicAggregationEnabled: boolean;
  publicRulesEnabled: boolean;
  remoteConfigs: RemoteConfigItem[];
  remoteConfigTagPalette: string[];
  nodeMaskEnabled: boolean;
  nodeMaskPublicBaseUrl: string;
  aggDefaultRefreshMinutes: number;
}

export interface NodeMaskEvent {
  at: number;
  stage: string;
  label: string;
  detail?: string | null;
}

export interface NodeMaskTaskDetail {
  placeholder: string;
  kind: "host" | "port" | "path" | "uuid" | "credential" | string;
  hint: string;
  length: number;
  occurrences: number;
  restored: number;
}

export interface NodeMaskDetailSummary {
  uniqueValues: number;
  storedValues: number;
  truncated: boolean;
  hosts: number;
  ports: number;
  paths: number;
  uuids: number;
  credentials: number;
  callbacks: number;
  replacedTotal: number;
  usedValues: number;
  verified: boolean;
}

export interface NodeMaskTask {
  id: number;
  startedAt: number;
  updatedAt: number;
  finishedAt: number | null;
  status: "running" | "success" | "failed" | string;
  stage: string;
  stageLabel: string;
  progress: number;
  target: string;
  shortCode: string | null;
  sourceCount: number | null;
  backendName: string | null;
  durationMs: number | null;
  error: string | null;
  events: NodeMaskEvent[];
  detailSummary?: NodeMaskDetailSummary;
  details?: NodeMaskTaskDetail[];
}

export interface NodeMaskStats {
  totalTasks: number;
  succeeded: number;
  failed: number;
  activeTasks: number;
  tokensActive: number;
  bytesActive: number;
  tokensCreated: number;
  callbackHits: number;
  tokensRemoved: number;
  tokensExpired: number;
}

export interface NodeMaskStatus {
  enabled: boolean;
  publicBaseUrl: string;
  callbackPathPrefix: string;
  requiresReachableDomain: boolean;
  active: NodeMaskTask[];
  recent: NodeMaskTask[];
  stats: NodeMaskStats;
}

export interface ShortLinkRecord {
  id: number;
  code: string;
  targetPath: string;
  note: string;
  ttlDays: number;
  enabled: boolean;
  expiresAt: number;
  createdAt: number;
  updatedAt: number;
  lastAccessedAt: number | null;
  accessCount: number;
}

export interface ShortLinkCreateInput {
  targetPath: string;
  code?: string;
  note?: string;
  ttlDays?: number;
}

export interface ShortLinkUpdateInput {
  note?: string;
  enabled?: boolean;
  ttlDays?: number;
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
  usingDefaultPassword?: boolean;
  expiresAt: number | null;
  version?: string;
  brandName?: string;
  brandIcon?: string;
}

export interface BackendUpsert {
  name?: string;
  url?: string;
  token?: string;
  adapter?: string;
  weight?: number;
  enabled?: boolean;
  drain?: boolean;
  timeoutMs?: number;
  tags?: string;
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
  source: "manual" | "managed" | string;
  adapter: string;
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
  cooldownSec: number;
}

export interface AlertSettingsInput {
  webhookUrl: string;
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

export interface SubscriptionInsight {
  key: string;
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


export interface CatalogImagePreset {
  id: string;
  label: string;
  tag: string;
  image: string;
  description?: string;
}

export interface CatalogEngine {
  id: string;
  name: string;
  description: string;
  driver: string;
  engine: string;
  protocol: string;
  image: string;
  imageRepository?: string;
  imageRepositories?: string[];
  images?: CatalogImagePreset[];
  defaultPort: number;
  containerPort: number;
  healthPath: string;
  multiInstance: boolean;
  requiresImage: boolean;
  docsUrl: string;
  tags: string[];
}

export interface VersionCheckResponse {
  ok: boolean;
  current: string;
  latest: string | null;
  updateAvailable: boolean;
  checkedAt: number;
  repoUrl: string;
  image: string;
  imageUrl: string;
  source: string;
  error: string | null;
}

export interface ConverterCatalogResponse {
  engines: CatalogEngine[];
  drivers: string[];
  defaults: { dockerApiUrl: string; dockerNetwork: string };
  warnings: string[];
}

export interface ConverterSettingsView {
  dockerApiUrl: string;
  dockerNetwork: string;
  dockerConfigured: boolean;
  autoUpdateCheckIntervalSec: number;
  dockerApiUrlSource?: string;
  detectedDockerApiUrl?: string;
}

export interface DockerNetworkDetail {
  name: string;
  driver: string;
  subnet: string;
  gateway: string;
  usedIps: string[];
  supportsStaticIp: boolean;
}

export interface ConverterTestResult {
  ok: boolean;
  error?: string;
  apiVersion?: string;
  networks?: string[];
  details?: DockerNetworkDetail[];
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
  ipAddress: string;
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
  details?: DockerNetworkDetail[];
  resolvedNetwork?: string;
}

export interface ConverterInstanceView {
  id: number;
  name: string;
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
  envKeys: string[];
  hasPreviousVersion: boolean;
  createdAt: number;
  updatedAt: number;
}

export interface ConverterListResponse {
  items: ConverterInstanceView[];
  settings: {
    dockerApiUrl: string;
    dockerNetwork: string;
    dockerConfigured: boolean;
    dockerApiUrlSource?: string;
    detectedDockerApiUrl?: string;
  };
  catalog: CatalogEngine[];
}

export interface InstallConverterInput {
  name: string;
  engine?: string;
  driver?: "docker";
  image?: string;
  port?: number;
  env?: Record<string, string>;
  dockerConfig?: DockerContainerConfig;
  autoUpdate?: boolean;
  updateIntervalSec?: number;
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

export type ConverterTaskStatus = "queued" | "running" | "success" | "error";

export interface ConverterTaskLogLine {
  at: number;
  level: "info" | "success" | "warn" | "error" | string;
  text: string;
}

export interface ConverterTaskSummary {
  id: number;
  action: string;
  instanceId: number | null;
  instanceName: string;
  status: ConverterTaskStatus | string;
  stage: string;
  stageLabel: string;
  message: string;
  error: string | null;
  createdAt: number;
  startedAt: number | null;
  finishedAt: number | null;
  logCount: number;
}

export interface ConverterTaskDetail extends ConverterTaskSummary {
  logs: ConverterTaskLogLine[];
}

export interface ConverterTaskListResponse {
  tasks: ConverterTaskSummary[];
  activeCount: number;
}

export interface ConverterTaskStartResponse {
  ok: boolean;
  async: boolean;
  task: ConverterTaskSummary;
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

export interface AggSourceView {
  id: number;
  name: string;
  url: string;
  host: string;
  userAgent: string;
  note: string;
  enabled: boolean;
  sortOrder: number;
  lastFetchAt: number | null;
  lastStatus: string;
  lastError: string;
  format: string;
  nodeCount: number;
  upload: number | null;
  download: number | null;
  total: number | null;
  expireAt: number | null;
  refreshIntervalMinutes: number;
  createdAt: number;
  updatedAt: number;
}

export interface AggSourceListResponse {
  items: AggSourceView[];
  defaultRefreshIntervalMinutes: number;
}

export interface AggSourceInput {
  name?: string;
  url?: string;
  userAgent?: string;
  note?: string;
  enabled?: boolean;
  refreshIntervalMinutes?: number;
}

export interface AggRefreshResult {
  ok: boolean;
  error: string;
  source: AggSourceView;
}

export interface AggRefreshAllResponse {
  ok: boolean;
  refreshed: number;
  failed: number;
  items: AggSourceView[];
}

export interface AggProfileGroup {
  name: string;
  count: number;
}

export interface AggProfileView {
  id: number;
  name: string;
  description: string;
  token: string;
  link: string;
  enabled: boolean;
  sortOrder: number;
  sourceIds: number[];
  sourceCount: number;
  includeKeywords: string;
  excludeKeywords: string;
  regionGroups: boolean;
  nodeCount: number;
  groups: AggProfileGroup[];
  lastAccessAt: number | null;
  accessCount: number;
  createdAt: number;
  updatedAt: number;
}

export interface AggProfileListResponse {
  items: AggProfileView[];
}

export interface AggProfileInput {
  name?: string;
  description?: string;
  sourceIds?: number[];
  includeKeywords?: string;
  excludeKeywords?: string;
  regionGroups?: boolean;
  enabled?: boolean;
}

export type RuleProfileStatus = "draft" | "published" | "offline" | "disabled";

export interface RuleProxyGroup {
  name: string;
  kind: "select" | "url-test" | "fallback" | "load-balance" | string;
  entries: string[];
  url: string;
  interval: number;
  timeout: number;
  tolerance: number;
}

export interface RuleProvider {
  name: string;
  behavior: "classical" | "domain" | "ipcidr" | string;
  format: "yaml" | "text" | string;
  url: string;
  interval: number;
}

export interface RuleProfileContent {
  proxyGroups: RuleProxyGroup[];
  ruleProviders: RuleProvider[];
  rules: string[];
}

export interface RuleIssue {
  severity: "error" | "warning" | string;
  field: string;
  line: number | null;
  message: string;
}

export interface RuleValidation {
  valid: boolean;
  errors: RuleIssue[];
  warnings: RuleIssue[];
  ruleCount: number;
  proxyGroupCount: number;
  ruleProviderCount: number;
  matchPolicy: string | null;
}

export interface RuleProfileLinks {
  ini: string;
  yaml: string;
  list: string;
}

export interface RuleProfileSummary {
  id: number;
  name: string;
  description: string;
  token: string;
  enabled: boolean;
  listedOnPublicPage: boolean;
  status: RuleProfileStatus;
  hasUnpublishedChanges: boolean;
  revision: number;
  publishedAt: number | null;
  publishedName: string | null;
  publishedRevision: number | null;
  lastAccessAt: number | null;
  accessCount: number;
  createdAt: number;
  updatedAt: number;
  ruleCount: number;
  proxyGroupCount: number;
  ruleProviderCount: number;
  valid: boolean;
  errorCount: number;
  warningCount: number;
  links: RuleProfileLinks;
}

export interface RuleImportSummary {
  format: string;
  source: string | null;
  warnings: string[];
}

export interface RuleProfileDetail extends RuleProfileSummary {
  content: RuleProfileContent;
  validation: RuleValidation;
  publicBaseUrl: string;
  importSummary?: RuleImportSummary;
}

export interface RuleProfileListResponse {
  items: RuleProfileSummary[];
  publicBaseUrl: string;
  defaultContent: RuleProfileContent;
}

export interface RuleProfileInput {
  name?: string;
  description?: string;
  enabled?: boolean;
  listedOnPublicPage?: boolean;
  content?: RuleProfileContent;
}

export interface RuleValidateResponse {
  validation: RuleValidation;
}

export interface RulePreviewResponse {
  format: "ini" | "yaml" | "list";
  content: string;
  validation: RuleValidation;
}

export interface RuleTestMatch {
  lineNumber: number;
  line: string;
  ruleType: string;
  payload: string;
  target: string;
}

export interface RuleTestResult {
  value: string;
  matched: RuleTestMatch | null;
  checked: number;
  skipped: number;
}

export interface RuleTestResponse {
  result: RuleTestResult;
}

