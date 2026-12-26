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
  /** Server-managed built-in rule id; locks the URL and prevents deletion. */
  builtinId?: string;
  /** Server-managed rule ID; the URL is derived from the rule route. */
  dynamicRuleId?: string;
}

export interface RemoteConfigOption {
  label: string;
  value: string;
  tags?: RemoteConfigTag[];
  builtin?: boolean;
  dynamic?: boolean;
}

export interface RemoteConfigGroup {
  label: string;
  options: RemoteConfigOption[];
}

export interface SelectorPolicyProfile {
  all: string[];
  regions: string[];
  append: string[];
  keep: string[];
  none: string[];
  preferred: Record<string, string[]>;
}

export interface RegionGroupTemplateProfile {
  type: "select" | "url-test" | "fallback" | "load-balance" | string;
  url: string;
  interval: number;
  timeout?: number | null;
  tolerance: number;
}

export interface RegionAliasRule {
  token: string;
  iso2: string;
}

export interface RulePostprocessProfile {
  baseSource: "builtin" | "upstream" | string;
  upstreamUrl: string;
  regionNamingFormat: string;
  regionFallbackName: string;
  regionFallbackEnabled: boolean;
  regionPruneUnused: boolean;
  regionGroupTemplate: RegionGroupTemplateProfile;
  regionSelectors: SelectorPolicyProfile;
  regionAliases: RegionAliasRule[];
  extraRules: string[];
  removedGroups: string[];
  /** 自动移除成员只剩 DIRECT 的策略组 */
  dropDirectOnlyGroups: boolean;
}

export interface RuleSourceInfo {
  kind: "builtin" | "remote" | "manual" | string;
  label: string;
  group: string;
  url: string;
  builtinId?: string;
}

export interface RuleEntrySpec {
  id: string;
  target: string;
  value: string;
  kind: "url" | "inline" | string;
  enabled: boolean;
}

export interface RuleGroupSpec {
  name: string;
  kind: string;
  members: string[];
  testUrl: string;
  interval?: number | null;
  timeout?: number | null;
  tolerance?: number | null;
  raw: string;
}

export interface RuleOptionsSpec {
  enableRuleGenerator: boolean;
  overwriteOriginalRules: boolean;
  clashRuleBase: string;
  extraLines: string[];
}

export interface RuleSpec {
  entries: RuleEntrySpec[];
  groups: RuleGroupSpec[];
  options: RuleOptionsSpec;
}

export interface DynamicRule {
  id: string;
  name: string;
  description: string;
  status: "draft" | "published" | string;
  source: RuleSourceInfo;
  spec: RuleSpec;
  profile: RulePostprocessProfile;
  createdAt: number;
  updatedAt: number;
  publishedAt?: number | null;
}

export interface RuleStats {
  entryCount: number;
  enabledEntries: number;
  urlEntries: number;
  inlineEntries: number;
  groupCount: number;
  extraRules: number;
}

export interface RuleIssue {
  severity: "error" | "warning" | "info" | string;
  code: string;
  params?: Record<string, string>;
  entryId?: string;
  field?: string;
}

export interface RuleValidation {
  ok: boolean;
  issues: RuleIssue[];
  stats: RuleStats;
}

export interface PreviewEntry {
  id: string;
  order: number;
  target: string;
  value: string;
  kind: string;
  enabled: boolean;
  ruleType?: string;
  isFinal: boolean;
}

export interface RouteTestResult {
  input: string;
  matched: boolean;
  target?: string | null;
  rule?: string | null;
  kind?: string | null;
  entryId?: string | null;
  skippedRulesets: number;
  validInput: boolean;
}

export interface RulePreview {
  renderedIni: string;
  entries: PreviewEntry[];
  groups: RuleGroupSpec[];
  extraRules: string[];
  finalEntry?: PreviewEntry | null;
  totals: RuleStats;
  dynamicGroupsHint: string[];
  routeTest?: RouteTestResult | null;
  validation: RuleValidation;
}

export interface RuleDetail extends DynamicRule {
  publicGroups: string[];
  publicUrl: string;
}

export interface RuleSummary {
  id: string;
  name: string;
  description: string;
  status: "draft" | "published" | string;
  source: RuleSourceInfo;
  stats: RuleStats;
  updatedAt: number;
  publishedAt?: number | null;
  publicGroups: string[];
  publicUrl: string;
  presetModified?: boolean;
}

export interface RuleSourceOption {
  kind: string;
  label: string;
  group: string;
  url: string;
  builtinId?: string;
}

export interface RuleInspectTarget {
  key: string;
  kind: "rule" | "public" | string;
  label: string;
  group: string;
  detail: string;
  status: string;
  tags?: RemoteConfigTag[];
  ruleId?: string;
  url?: string;
}

export interface RuleParseResponse {
  source: RuleSourceInfo;
  spec: RuleSpec;
  profile: RulePostprocessProfile;
  validation: RuleValidation;
}

export interface RuleDraftInput {
  name: string;
  description: string;
  source: RuleSourceInfo;
  spec: RuleSpec;
  profile: RulePostprocessProfile;
}

export interface EvidenceItem {
  kind: string;
  label: string;
  target: string;
  detail?: string;
}

export interface CapabilityFinding {
  id: string;
  count: number;
  evidence: EvidenceItem[];
}

export interface RegionSplit {
  iso2: string;
  nameZh: string;
  nameEn: string;
  flag: string;
  kind: "routed" | "selectable" | "group_only" | string;
  targets: string[];
  selectors: string[];
  evidence: EvidenceItem[];
}

export interface TargetRole {
  target: string;
  role: string;
  count: number;
  groupKind: string;
}

export interface TrafficSummary {
  total: number;
  proxy: number;
  direct: number;
  reject: number;
  unknown: number;
}

export interface RoutingAnalysis {
  finalTarget: string;
  finalRole: string;
  chinaMode: string;
  chinaDirect: EvidenceItem[];
  chinaProxy: EvidenceItem[];
  regionSplits: RegionSplit[];
  targets: TargetRole[];
  traffic: TrafficSummary;
}

export interface InspectedEntry {
  id: string;
  kind: string;
  target: string;
  value: string;
  ruleType: string;
  payload: string;
  sourceLabel: string;
  enabled: boolean;
  role: string;
  tags?: string[];
}

export interface InspectedGroup {
  name: string;
  kind: string;
  role: string;
  members: string[];
  testUrl: string;
}

export interface InspectionSummary {
  format: string;
  totalEntries: number;
  enabledEntries: number;
  rulesetCount: number;
  inlineCount: number;
  extraCount: number;
  groupCount: number;
  finalTarget: string;
  finalRole: string;
  dynamicFeatures: string[];
  entriesTruncated: boolean;
}

export interface RuleInspection {
  targetKind: "internal" | "external" | string;
  name: string;
  status: string;
  ruleId: string;
  summary: InspectionSummary;
  capabilities: CapabilityFinding[];
  routing: RoutingAnalysis;
  groups: InspectedGroup[];
  entries: InspectedEntry[];
}

export type AnnouncementLevel = "info" | "success" | "warning" | "danger";

/** 公开页公告：后台可配置级别、生效时间窗与是否允许访客关闭。 */
export interface AnnouncementItem {
  id: string;
  title: string;
  content: string;
  level: AnnouncementLevel;
  enabled: boolean;
  dismissible: boolean;
  startAt: number | null;
  endAt: number | null;
  updatedAt: number;
}

/** 公开引导配置下发的公告：revision 变化后，已关闭的访客会重新看到它。 */
export interface PublicAnnouncement {
  id: string;
  title: string;
  content: string;
  level: AnnouncementLevel;
  dismissible: boolean;
  revision: string;
  endsAt: number | null;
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
  defaultSubscriptionName: string;
  geoMode: "online" | "local" | "auto" | "off";
  geoLocalDbPath: string;
  publicBaseUrl: string;
  builtinRulesEnabled: boolean;
  builtinFetchMode: "auto" | "self_hosted" | "mirror";
  regionPolicyGeoFallback: boolean;
  regionPolicyConflict: "name_first" | "geo_first";
  regionPriority: string[];
  rulePostprocess: RulePostprocessProfile;
  dynamicRules: DynamicRule[];
  shortLinkEnabled: boolean;
  shortLinkDefaultTtlDays: number;
  shortLinkSlidingRenewal: boolean;
  shortLinkPublicBaseUrl: string;
  shortLinkCreatePerMinute: number;
  publicPageEnabled: boolean;
  publicConvertEnabled: boolean;
  publicAggregationEnabled: boolean;
  remoteConfigs: RemoteConfigItem[];
  remoteConfigTagPalette: string[];
  announcements: AnnouncementItem[];
  nodeMaskEnabled: boolean;
  nodeMaskPublicBaseUrl: string;
  aggDefaultRefreshMinutes: number;
  proxyMode: "system" | "direct" | "proxy";
  proxyUrl: string;
  proxyBypass: string;
  maskSubscriptionUrls: boolean;
  starGate: StarGateSettings;
}

/** GitHub Star 验证配置（Device Flow；仅保留可选的 Client ID / 仓库覆盖）。 */
export interface StarGateSettings {
  clientId: string;
  repo: string;
}

/** 当前后台验证结果（不含任何 GitHub 令牌）。 */
export interface StarSessionView {
  login: string;
  avatarUrl: string;
  starred: boolean;
  ownerExempt: boolean;
  verifiedAt: number;
  expiresAt: number;
}

export interface StarGateStatus {
  maskSubscriptionUrls: boolean;
  subscriptionUrlsMasked: boolean;
  rechecking?: boolean;
  clientId: string;
  clientIdSource: "settings" | "env" | "builtin" | "none";
  repo: string;
  repoSource: "settings" | "env" | "builtin" | "none";
  owner: string | null;
  session: StarSessionView | null;
}

export interface StarDeviceStart {
  flowId: string;
  userCode: string;
  verificationUri: string;
  verificationUriComplete: string | null;
  expiresIn: number;
  interval: number;
}

export interface StarPollResult {
  state: "pending" | "complete" | "expired" | "denied" | "error";
  message: string;
  interval: number | null;
  session: StarSessionView | null;
}

export interface ProxyCheckSystemEnv {
  httpProxy: string;
  httpsProxy: string;
  allProxy: string;
  noProxy: string;
}

export interface ProxyExitResult {
  ok: boolean;
  ip: string;
  source: string;
  elapsedMs: number;
  error: string;
  geo?: IpGeoInfo | null;
}

export interface ProxyCheckResult {
  mode: "system" | "direct" | "proxy";
  system: ProxyCheckSystemEnv;
  systemDetected: boolean;
  exit: ProxyExitResult;
}

export interface ProxyCheckRequest {
  proxyMode: "system" | "direct" | "proxy";
  proxyUrl: string;
  proxyBypass: string;
  targets?: string[];
}

export interface RegionSourceCounts {
  nameFlag: number;
  nameStrong: number;
  nameWeak: number;
  serverGeo: number;
  fallback: number;
}

export interface RegionPolicyReport {
  ruleId?: string;
  groupsCreated: string[];
  groupsUpdated: number;
  groupsRemoved: number;
  countryCounts: Record<string, number>;
  sourceCounts: RegionSourceCounts;
  conflicts: number;
  unmatched: number;
  geoLookups: number;
  geoCacheHits: number;
  geoDegraded: boolean;
  fallbackReason?: string;
  durationMs: number;
}

export interface RegionDiagnosticEntry {
  ts: number;
  report: RegionPolicyReport;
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
  maskSubscriptionUrls?: boolean;
  subscriptionUrlsMasked?: boolean;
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
  commit?: string;
  branch?: string;
  os?: string;
  arch?: string;
  releaseTitle?: string | null;
  releaseNotes?: string | null;
  releaseUrl?: string | null;
  publishedAt?: string | null;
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
  pauseRefresh: boolean;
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

export type AggOutputFormat = "auto" | "clash" | "singbox" | "base64" | "uri";
export type AggNodeSort = "default" | "region" | "name";

export interface AggSourceInput {
  name?: string;
  url?: string;
  userAgent?: string;
  note?: string;
  enabled?: boolean;
  pauseRefresh?: boolean;
  refreshIntervalMinutes?: number;
  skipFetch?: boolean;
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
  prefixSourceName: boolean;
  dedupNodes: boolean;
  renameNodes: boolean;
  keepNodeTraits: boolean;
  nodeSort: AggNodeSort;
  ruleConfigUrl: string;
  nodeCount: number;
  groups: AggProfileGroup[];
  shortLinkCount: number;
  activeShortLinkCount: number;
  issuedLinkCount: number;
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
  prefixSourceName?: boolean;
  dedupNodes?: boolean;
  renameNodes?: boolean;
  keepNodeTraits?: boolean;
  nodeSort?: AggNodeSort;
  ruleConfigUrl?: string;
  enabled?: boolean;
}

export interface AggProfileAccessLog {
  id: number;
  profileId: number;
  ts: number;
  clientIp: string;
  userAgent: string;
  format: string;
  via: "direct" | "short_link" | "convert" | string;
  shortCode: string;
  ruleUrl: string;
  nodeCount: number;
  status: number;
}

export interface AggProfileDailyTrendItem {
  date: string;
  count: number;
}

export interface AggProfileStatsResponse {
  profileId: number;
  profileName: string;
  directLink: string;
  directLinkEnabled: boolean;
  issuedLinkCount: number;
  activeShortLinkCount: number;
  totalShortLinkCount: number;
  totalAccessCount: number;
  lastAccessAt: number | null;
  access24h: number;
  access7d: number;
  uniqueIps7d: number;
  uniqueIpsTotal: number;
  byFormat: AggFacetItem[];
  byVia: AggFacetItem[];
  dailyTrend: AggProfileDailyTrendItem[];
  shortLinks: ShortLinkRecord[];
}

export interface AggProfileLogsResponse {
  items: AggProfileAccessLog[];
  total: number;
  page: number;
  pageSize: number;
}

export interface AggNodeItem {
  index: number;
  name: string;
  protocol: string;
  server: string;
  port: number | null;
  region: string;
  regionCode: string;
  network: string;
  tls: boolean;
  isInfoNode: boolean;
  clashSupported: boolean;
  sourceId: number;
  sourceName: string;
}

export interface AggFacetItem {
  name: string;
  count: number;
}

export interface AggRegionFacetItem {
  name: string;
  code: string;
  count: number;
}

export interface AggSourceFacetItem {
  id: number;
  name: string;
  count: number;
}

export interface AggSourceNodesResponse {
  sourceId: number;
  sourceName: string;
  format: string;
  lastFetchAt: number | null;
  total: number;
  supportedCount: number;
  infoCount: number;
  protocols: AggFacetItem[];
  regions: AggRegionFacetItem[];
  nodes: AggNodeItem[];
}

export interface AggProfileNodesResponse {
  profileId: number;
  profileName: string;
  totalRaw: number;
  total: number;
  filteredOutCount: number;
  dedupedCount: number;
  protocols: AggFacetItem[];
  regions: AggRegionFacetItem[];
  sources: AggSourceFacetItem[];
  nodes: AggNodeItem[];
  truncated: boolean;
}

export interface AggProfilePreviewResponse {
  totalRaw: number;
  total: number;
  filteredOutCount: number;
  dedupedCount: number;
  protocols: AggFacetItem[];
  regions: AggRegionFacetItem[];
  sources: AggSourceFacetItem[];
  nodes: AggNodeItem[];
  truncated: boolean;
}
