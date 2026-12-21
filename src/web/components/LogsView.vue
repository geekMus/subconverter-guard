<script setup lang="ts">
import type { BackendView, BlacklistType, LogStorageStats, RequestLogRecord } from "@shared/types";
import {
  ChevronLeft,
  ChevronRight,
  Download,
  Inbox,
  RefreshCw,
  Search,
  ShieldBan,
  SlidersHorizontal,
  Trash2,
} from "lucide-vue-next";
import { computed, onBeforeUnmount, onMounted, reactive, ref, watch } from "vue";
import { api, type LogQueryParams } from "../api";
import { ensureIpGeo, ipGeoText } from "../ipGeo";
import {
  ACTION_META,
  formatBytes,
  formatClock,
  formatFullTime,
  formatInterval,
  formatTime,
} from "../format";
import RequestLogDetail from "./RequestLogDetail.vue";
import ConfirmDialog from "./ui/ConfirmDialog.vue";
import EmptyState from "./ui/EmptyState.vue";
import UiButton from "./ui/UiButton.vue";
import UiDialog from "./ui/UiDialog.vue";
import UiSelect from "./ui/UiSelect.vue";

const props = defineProps<{
  presetFilter?: { ip?: string; domain?: string; subId?: string; target?: string } | null;
  backends?: BackendView[];
}>();

const emit = defineEmits<{
  consumePreset: [];
  quickBan: [payload: { type: BlacklistType; pattern: string; reason: string }];
  notify: [msg: string, tone?: "ok" | "err"];
}>();

const EMPTY_FILTERS = {
  q: "",
  ip: "",
  subId: "",
  domain: "",
  target: "",
  action: "",
  backendId: "",
  range: "",
};

const RANGE_OPTIONS = [
  { value: "", label: "全部时间" },
  { value: "1h", label: "近 1 小时" },
  { value: "24h", label: "近 24 小时" },
  { value: "7d", label: "近 7 天" },
  { value: "30d", label: "近 30 天" },
];
type LogFilterKey = keyof typeof EMPTY_FILTERS;

// The form edits a draft; only appliedFilters drive fetching, live SSE matching and exports.
const filters = reactive({ ...EMPTY_FILTERS });
const appliedFilters = reactive({ ...EMPTY_FILTERS });

function normalizedFilters(source: typeof filters): typeof EMPTY_FILTERS {
  return {
    q: source.q.trim(),
    ip: source.ip.trim(),
    subId: source.subId.trim(),
    domain: source.domain.trim(),
    target: source.target.trim(),
    action: source.action,
    backendId: source.backendId,
    range: source.range,
  };
}

const backendOptions = computed(() => [
  { value: "", label: "全部后端" },
  ...(props.backends ?? []).map((backend) => ({
    value: String(backend.id),
    label: backend.name || `后端 #${backend.id}`,
  })),
]);

function appliedApiParams(): LogQueryParams {
  const { range, backendId, ...rest } = appliedFilters;
  const params: LogQueryParams = {
    ...rest,
    backendId: backendId ? Number(backendId) : undefined,
  };
  const hours =
    range === "1h" ? 1 : range === "24h" ? 24 : range === "7d" ? 168 : range === "30d" ? 720 : 0;
  if (hours > 0) {
    const now = Date.now();
    params.from = now - hours * 3_600_000;
    params.to = now + 1000;
  }
  return params;
}

const hasUnappliedFilters = computed(() => {
  const draft = normalizedFilters(filters);
  return (Object.keys(EMPTY_FILTERS) as LogFilterKey[]).some(
    (key) => draft[key] !== appliedFilters[key],
  );
});

const actionOptions = [
  { value: "", label: "全部结果" },
  { value: "allow", label: "放行" },
  { value: "block", label: "黑名单拦截" },
  { value: "ratelimit", label: "频率限制" },
  { value: "error", label: "后端异常" },
];

const items = ref<RequestLogRecord[]>([]);
const total = ref(0);
const storage = ref<LogStorageStats | null>(null);
const page = ref(1);
const pageSize = 30;
const loading = ref(false);
const selected = ref<RequestLogRecord | null>(null);
const liveEnabled = ref(true);
const sseConnected = ref(false);
const confirmClearOpen = ref(false);
const clearing = ref(false);
const showAdvanced = ref(false);
let eventSource: EventSource | null = null;

const totalPages = computed(() => Math.max(1, Math.ceil(total.value / pageSize)));

function cacheMeta(status: string | null): { label: string; className: string } | null {
  if (status === "hit") return { label: "使用缓存", className: "st-pill--ok" };
  if (status === "coalesced") return { label: "同时请求合并", className: "st-pill--accent" };
  if (status === "stale") return { label: "使用过期缓存", className: "st-pill--warn" };
  return null;
}

const extraFilterCount = computed(
  () =>
    [filters.ip, filters.subId, filters.domain, filters.target].filter((v) => v.trim() !== "").length +
    (filters.backendId ? 1 : 0) +
    (filters.range ? 1 : 0),
);

const liveDotClass = computed(() => {
  if (!liveEnabled.value) return "bg-ink-3";
  return sseConnected.value ? "bg-ok st-dot--pulse" : "bg-warn";
});

const liveLabel = computed(() => {
  if (!liveEnabled.value) return "已暂停实时更新";
  return sseConnected.value ? "实时更新中" : "连接中...";
});

async function loadStorage() {
  try {
    storage.value = await api.logStorage();
  } catch {
    // storage card is non-critical
  }
}

let fetchSeq = 0;

async function fetchLogs(targetPage = page.value) {
  const seq = ++fetchSeq;
  loading.value = true;
  page.value = targetPage;
  try {
    const res = await api.logs({
      ...appliedApiParams(),
      page: page.value,
      pageSize,
    });
    if (seq !== fetchSeq) return;
    items.value = res.items;
    total.value = res.total;
    void ensureIpGeo(res.items.map((item) => item.clientIp));
  } catch (err) {
    if (seq !== fetchSeq) return;
    emit("notify", `加载日志失败：${err instanceof Error ? err.message : "未知错误"}`, "err");
  } finally {
    if (seq === fetchSeq) loading.value = false;
  }
}

function applyFilters() {
  Object.assign(appliedFilters, normalizedFilters(filters));
  void fetchLogs(1);
}

function resetFilters() {
  Object.assign(filters, EMPTY_FILTERS);
  Object.assign(appliedFilters, EMPTY_FILTERS);
  void fetchLogs(1);
}

function matchesAppliedFilter(log: RequestLogRecord): boolean {
  if (appliedFilters.ip && !log.clientIp.includes(appliedFilters.ip)) return false;
  if (appliedFilters.subId && !log.subIds.some((id) => id.includes(appliedFilters.subId))) return false;
  if (
    appliedFilters.domain &&
    !log.subDomains.some((d) => d.includes(appliedFilters.domain.toLowerCase()))
  ) {
    return false;
  }
  if (appliedFilters.target && log.target !== appliedFilters.target.toLowerCase()) return false;
  if (appliedFilters.action && log.action !== appliedFilters.action) return false;
  if (appliedFilters.backendId && String(log.backendId ?? "") !== appliedFilters.backendId) return false;
  if (appliedFilters.q) {
    const q = appliedFilters.q.toLowerCase();
    const hay = [
      log.clientIp,
      ipGeoText(log.clientIp),
      log.userAgent,
      log.configUrl,
      log.queryRaw,
      ...log.subIds,
      ...log.subUrls,
      ...log.subDomains,
      log.backendName ?? "",
      log.routeRule ?? "",
      log.errorMessage ?? "",
    ]
      .join(" ")
      .toLowerCase();
    if (!hay.includes(q)) return false;
  }
  return true;
}

function connectSse() {
  disconnectSse();
  if (!liveEnabled.value) return;
  eventSource = new EventSource("/api/admin/events", { withCredentials: true });
  eventSource.onopen = () => {
    sseConnected.value = true;
  };
  eventSource.onerror = () => {
    sseConnected.value = false;
  };
  eventSource.addEventListener("log", (ev) => {
    try {
      const log = JSON.parse((ev as MessageEvent<string>).data) as RequestLogRecord;
      void ensureIpGeo([log.clientIp]);
      if (storage.value) {
        storage.value.totalLogs += 1;
        storage.value.newestTs = Math.max(storage.value.newestTs ?? log.ts, log.ts);
        storage.value.oldestTs = Math.min(storage.value.oldestTs ?? log.ts, log.ts);
        if (storage.value.maxRows > 0) {
          storage.value.overLimitLogs = Math.max(0, storage.value.totalLogs - storage.value.maxRows);
        }
      }
      if (matchesAppliedFilter(log)) {
        total.value += 1;
        if (page.value === 1) {
          items.value = [log, ...items.value].slice(0, pageSize);
        }
      }
    } catch {
      // ignore malformed SSE payload
    }
  });
}

function disconnectSse() {
  if (eventSource) {
    eventSource.close();
    eventSource = null;
  }
  sseConnected.value = false;
}

watch(liveEnabled, () => {
  if (liveEnabled.value) connectSse();
  else disconnectSse();
});

watch(
  () => props.presetFilter,
  (preset) => {
    if (!preset) return;
    filters.q = "";
    filters.ip = preset.ip ?? "";
    filters.subId = preset.subId ?? "";
    filters.domain = preset.domain ?? "";
    filters.target = preset.target ?? "";
    filters.action = "";
    Object.assign(appliedFilters, normalizedFilters(filters));
    emit("consumePreset");
    void fetchLogs(1);
  },
  { immediate: true },
);

function requestClearLogs() {
  confirmClearOpen.value = true;
}

async function confirmClearLogs() {
  clearing.value = true;
  try {
    const res = await api.pruneLogs();
    emit("notify", `已清空 ${res.deleted} 条日志`, "ok");
    selected.value = null;
    confirmClearOpen.value = false;
    fetchLogs(1);
    loadStorage();
  } catch (err) {
    emit("notify", `清空失败：${err instanceof Error ? err.message : "未知错误"}`, "err");
  } finally {
    clearing.value = false;
  }
}

function downloadExport(format: "csv" | "json") {
  const href = api.exportLogsUrl(appliedApiParams(), format);
  window.open(href, "_blank");
}

onMounted(() => {
  if (!props.presetFilter) {
    fetchLogs(1);
  }
  loadStorage();
  connectSse();
});

onBeforeUnmount(() => {
  disconnectSse();
});
</script>

<template>
  <div class="st-page st-page--fill">
    <!-- Toolbar: filters + log actions -->
    <form class="st-card st-toolbar-card" @submit.prevent="applyFilters">
      <div class="flex flex-wrap items-end gap-2">
        <div class="flex w-full items-end gap-2 sm:contents">
          <label class="st-filter-field min-w-0 flex-1 sm:min-w-[240px]">
            <span class="st-filter-label">关键词</span>
            <div class="relative">
              <Search
                class="pointer-events-none absolute top-1/2 left-3 h-3.5 w-3.5 -translate-y-1/2 text-ink-3"
              />
              <input
                v-model="filters.q"
                type="text"
                placeholder="IP、订阅地址、订阅 ID、后端或错误信息"
                class="field pl-9"
              />
            </div>
          </label>
          <UiButton :aria-expanded="showAdvanced" @click="showAdvanced = !showAdvanced" variant="quiet" size="sm" class="shrink-0 px-3 sm:hidden">
            <SlidersHorizontal class="h-3.5 w-3.5" />
            {{ showAdvanced ? "收起" : "更多筛选" }}
            <span
              v-if="extraFilterCount > 0"
              class="rounded-full bg-brand-soft px-1.5 py-0.5 font-mono text-[10px] font-semibold text-brand-text"
            >
              {{ extraFilterCount }}
            </span>
          </UiButton>
        </div>
        <div
          :class="
            showAdvanced
              ? 'flex w-full flex-wrap items-end gap-2 sm:contents'
              : 'hidden sm:contents'
          "
        >
          <label class="st-filter-field w-[calc(50%-0.25rem)] sm:w-[142px]">
            <span class="st-filter-label">客户端 IP</span>
            <input
              v-model="filters.ip"
              type="text"
              placeholder="例如 1.1.1.1"
              class="field mono"
            />
          </label>
          <label class="st-filter-field w-[calc(50%-0.25rem)] sm:w-[142px]">
            <span class="st-filter-label">订阅 ID</span>
            <input
              v-model="filters.subId"
              type="text"
              placeholder="订阅 ID"
              class="field mono"
            />
          </label>
          <label class="st-filter-field w-[calc(50%-0.25rem)] sm:w-[152px]">
            <span class="st-filter-label">订阅域名</span>
            <input
              v-model="filters.domain"
              type="text"
              placeholder="sub.example.com"
              class="field mono"
            />
          </label>
          <label class="st-filter-field w-[calc(50%-0.25rem)] sm:w-[118px]">
            <span class="st-filter-label">转换格式</span>
            <input
              v-model="filters.target"
              type="text"
              placeholder="clash"
              class="field mono"
            />
          </label>
          <div class="st-filter-field w-[calc(50%-0.25rem)] sm:w-[142px]">
            <span class="st-filter-label">后端</span>
            <UiSelect v-model="filters.backendId" :options="backendOptions" aria-label="按后端筛选" />
          </div>
          <div class="st-filter-field w-[calc(50%-0.25rem)] sm:w-[128px]">
            <span class="st-filter-label">时间范围</span>
            <UiSelect v-model="filters.range" :options="RANGE_OPTIONS" aria-label="按时间范围筛选" />
          </div>
        </div>
        <div class="flex w-full items-end gap-2 sm:contents">
          <div class="st-filter-field min-w-0 flex-1 sm:w-[136px] sm:flex-none">
            <span class="st-filter-label">请求结果</span>
            <UiSelect v-model="filters.action" :options="actionOptions" aria-label="按请求结果筛选" />
          </div>
          <div class="flex shrink-0 items-center gap-1.5 sm:gap-2">
            <UiButton type="submit" :title="hasUnappliedFilters ? '筛选条件已修改，点击筛选生效' : '应用筛选条件'" variant="primary" size="sm" class="px-3">
              <span
                v-if="hasUnappliedFilters"
                class="h-1.5 w-1.5 rounded-full bg-warn"
                aria-hidden="true"
              />
              筛选
            </UiButton>
            <UiButton @click="resetFilters" variant="ghost" size="sm" class="px-2.5">
              重置
            </UiButton>
          </div>
        </div>
        <div class="st-toolbar-actions flex w-full flex-wrap items-center gap-2 sm:ml-auto sm:w-auto sm:self-stretch">
          <UiButton :title="liveEnabled ? '点击暂停实时更新' : '点击恢复实时更新'" :class="{ 'st-live-btn--on': liveEnabled }" @click="liveEnabled = !liveEnabled" variant="quiet" size="sm" class="gap-1.5 px-2.5 sm:gap-2 sm:px-3">
            <span class="st-dot" :class="liveDotClass" />
            {{ liveLabel }}
          </UiButton>
          <UiButton
            title="按当前筛选条件流式导出全部匹配日志"
            @click="downloadExport('csv')"
            variant="quiet"
            size="sm"
            class="px-2.5 sm:px-3"
          >
            <Download class="h-3.5 w-3.5" />
            导出 CSV
          </UiButton>
          <UiButton
            title="按当前筛选条件流式导出全部匹配日志"
            @click="downloadExport('json')"
            variant="quiet"
            size="sm"
            class="px-2.5 sm:px-3"
          >
            <Download class="h-3.5 w-3.5" />
            导出 JSON
          </UiButton>
          <UiButton @click="requestClearLogs" variant="danger-quiet" size="sm" class="px-2.5 sm:px-3">
            <Trash2 class="h-3.5 w-3.5" />
            清空
          </UiButton>
          <UiButton :disabled="loading" @click="fetchLogs(page)" variant="quiet" size="sm" class="px-2.5 sm:px-3">
            <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': loading }" />
            刷新
          </UiButton>
        </div>
      </div>
    </form>

    <!-- Log storage & retention summary -->
    <div
      v-if="storage"
      class="st-log-meta flex flex-wrap items-center gap-x-4 gap-y-1 text-[11.5px] text-ink-2"
    >
      <span>
        日志总数
        <strong class="mono font-semibold text-ink">{{ storage.totalLogs.toLocaleString() }}</strong> 条
      </span>
      <span>
        最长保留
        <strong class="mono font-semibold text-ink">{{ storage.retentionDays }}</strong> 天 · 最多
        <strong class="mono font-semibold text-ink">{{ storage.maxRows.toLocaleString() }}</strong> 条
      </span>
      <span>每 {{ formatInterval(storage.cleanupIntervalSec) }} 自动清理</span>
      <span>
        最早
        <span class="mono text-ink-2">{{ storage.oldestTs ? formatTime(storage.oldestTs) : "—" }}</span>
      </span>
      <span>
        最新
        <span class="mono text-ink-2">{{ storage.newestTs ? formatTime(storage.newestTs) : "—" }}</span>
      </span>
      <span>
        数据库占用 <span class="mono text-ink-2">{{ formatBytes(storage.databaseBytes) }}</span>
      </span>
      <span v-if="storage.expiredLogs > 0" class="font-medium text-warn">
        过期待清理 {{ storage.expiredLogs.toLocaleString() }} 条
      </span>
      <span v-if="storage.overLimitLogs > 0" class="font-medium text-warn">
        超出上限待清理 {{ storage.overLimitLogs.toLocaleString() }} 条
      </span>
    </div>

    <!-- Table -->
    <div class="st-card st-table-card overflow-hidden">
      <div class="st-table-scroll overflow-x-auto">
        <table class="st-table w-full" :class="{ 'st-table--fill': !loading && items.length === 0 }">
          <thead>
            <tr>
              <th>时间</th>
              <th>请求 IP</th>
              <th>状态</th>
              <th class="hidden xl:table-cell">订阅 ID</th>
              <th class="hidden md:table-cell">订阅地址 / 域名</th>
              <th class="hidden xl:table-cell">转换格式</th>
              <th class="hidden text-right xl:table-cell">耗时</th>
              <th class="text-right">操作</th>
            </tr>
          </thead>
          <tbody>
            <template v-if="loading && items.length === 0">
              <tr v-for="r in 6" :key="r">
                <td
                  v-for="c in 8"
                  :key="c"
                  class="!py-3.5"
                  :class="{
                    'hidden xl:table-cell': c === 4 || c === 6 || c === 7,
                    'hidden md:table-cell': c === 5,
                  }"
                >
                  <div
                    class="st-skeleton h-3.5"
                    :style="{ width: c === 1 ? '84px' : c === 5 ? '200px' : c === 8 ? '48px' : '104px', marginLeft: c >= 7 ? 'auto' : 0 }"
                  />
                </td>
              </tr>
            </template>

            <tr
              v-for="row in items"
              v-else
              :key="row.id"
              class="st-table__row group cursor-pointer"
              tabindex="0"
              @click="selected = row"
              @keydown.enter="selected = row"
              @keydown.space.prevent="selected = row"
            >
              <td class="mono text-[11px] whitespace-nowrap text-ink-3">
                <span class="sm:hidden">{{ formatClock(row.ts) }}</span>
                <span class="hidden sm:inline">{{ formatTime(row.ts) }}</span>
              </td>
              <td class="whitespace-nowrap">
                <div class="mono font-medium text-ink">{{ row.clientIp }}</div>
                <div
                  v-if="ipGeoText(row.clientIp)"
                  class="mt-0.5 max-w-[220px] truncate text-[10.5px] text-ink-3"
                  :title="ipGeoText(row.clientIp)"
                >
                  {{ ipGeoText(row.clientIp) }}
                </div>
              </td>
              <td class="whitespace-nowrap">
                <div class="flex flex-wrap items-center gap-1">
                  <span class="st-pill st-pill--dot" :class="ACTION_META[row.action].className">
                    {{ ACTION_META[row.action].label }}
                    <span class="mono hidden font-normal opacity-70 sm:inline">{{ row.statusCode }}</span>
                  </span>
                  <span
                    v-if="row.failover"
                    class="st-pill st-pill--warn hidden px-1.5 text-[10px] sm:inline-flex"
                    :title="`自动切换：共尝试了 ${row.attemptCount} 个后端节点`"
                  >
                    切换×{{ row.attemptCount }}
                  </span>
                  <span
                    v-if="cacheMeta(row.cacheStatus)"
                    class="st-pill hidden px-1.5 text-[10px] xl:inline-flex"
                    :class="cacheMeta(row.cacheStatus)!.className"
                  >
                    {{ cacheMeta(row.cacheStatus)!.label }}
                  </span>
                </div>
              </td>
              <td class="hidden max-w-[160px] xl:table-cell">
                <div v-if="row.subIds.length > 0" class="flex flex-wrap items-center gap-1">
                  <span
                    v-for="id in row.subIds.slice(0, 2)"
                    :key="id"
                    class="st-id-chip mono"
                  >
                    {{ id }}
                  </span>
                  <span v-if="row.subIds.length > 2" class="text-[10.5px] text-ink-3">
                    +{{ row.subIds.length - 2 }}
                  </span>
                </div>
                <span v-else class="text-ink-3">—</span>
              </td>
              <td class="hidden max-w-[300px] md:table-cell">
                <div v-if="row.subUrls.length > 0" class="min-w-0">
                  <div class="truncate">
                    <span class="mono text-ink">{{ row.subDomains[0] || row.subUrls[0] }}</span>
                    <span v-if="row.subUrls.length > 1" class="ml-1 text-[10.5px] text-ink-3">
                      等 {{ row.subUrls.length }} 条
                    </span>
                  </div>
                  <div class="mono truncate text-[10.5px] text-ink-3">{{ row.subUrls[0] }}</div>
                </div>
                <span v-else class="mono text-ink-3">{{ row.path }}</span>
              </td>
              <td class="mono hidden whitespace-nowrap text-ink-2 xl:table-cell">
                {{ row.target || "—" }}
              </td>
              <td class="mono hidden text-right whitespace-nowrap text-ink-2 xl:table-cell">
                {{ row.latencyMs }} ms
              </td>
              <td class="text-right whitespace-nowrap" @click.stop>
                <button
                  type="button"
                  title="拉黑该 IP"
                  aria-label="拉黑该 IP"
                  class="st-icon-btn st-icon-btn--danger h-8 w-8 opacity-0 transition-opacity group-hover:opacity-100 focus-visible:opacity-100 max-lg:opacity-100"
                  @click="
                    emit('quickBan', { type: 'ip', pattern: row.clientIp, reason: `来自日志 #${row.id}` })
                  "
                >
                  <ShieldBan class="h-3.5 w-3.5" />
                </button>
              </td>
            </tr>

            <tr v-if="!loading && items.length === 0">
              <td colspan="8" class="!p-0">
                <EmptyState
                  :icon="Inbox"
                  title="暂无匹配的请求日志"
                  description="调整筛选条件，或等待新请求"
                />
              </td>
            </tr>
          </tbody>
        </table>
      </div>

      <!-- Pagination -->
      <div class="flex items-center justify-between gap-3 border-t border-line px-4 py-3 text-xs">
        <span class="text-ink-3">
          共 <strong class="mono font-medium text-ink">{{ total }}</strong> 条记录
        </span>
        <div class="flex items-center gap-1.5">
          <button
            type="button"
            class="st-icon-btn h-8 w-8 border border-line"
            aria-label="上一页"
            :disabled="page <= 1"
            @click="fetchLogs(page - 1)"
          >
            <ChevronLeft class="h-4 w-4" />
          </button>
          <span class="mono px-2 text-[11.5px] text-ink-2">{{ page }} / {{ totalPages }}</span>
          <button
            type="button"
            class="st-icon-btn h-8 w-8 border border-line"
            aria-label="下一页"
            :disabled="page >= totalPages"
            @click="fetchLogs(page + 1)"
          >
            <ChevronRight class="h-4 w-4" />
          </button>
        </div>
      </div>
    </div>

    <!-- Detail modal -->
    <UiDialog
      :open="selected !== null"
      size="xl"
      :title="selected ? '请求详情 #' + selected.id : '请求详情'"
      :description="selected ? formatFullTime(selected.ts) : undefined"
      @update:open="(value) => !value && (selected = null)"
    >
      <RequestLogDetail
        v-if="selected"
        :log="selected"
        @quick-ban="(payload) => emit('quickBan', payload)"
        @notify="(msg, tone) => emit('notify', msg, tone)"
      />
      <template #footer>
        <div class="flex w-full flex-wrap items-center justify-between gap-2">
          <UiButton
            variant="danger-quiet"
            size="sm"
            @click="
              selected &&
                emit('quickBan', {
                  type: 'ip',
                  pattern: selected.clientIp,
                  reason: `来自日志 #${selected.id}`,
                })
            "
          >
            <ShieldBan class="h-3.5 w-3.5" />
            拉黑 IP
          </UiButton>
          <UiButton variant="quiet" size="sm" @click="selected = null">关闭</UiButton>
        </div>
      </template>
    </UiDialog>

    <ConfirmDialog
      :open="confirmClearOpen"
      title="清空全部日志"
      message="确认清空全部历史请求日志吗？此操作不可恢复。"
      confirm-label="清空日志"
      :loading="clearing"
      @update:open="confirmClearOpen = $event"
      @confirm="confirmClearLogs"
    />
  </div>
</template>
