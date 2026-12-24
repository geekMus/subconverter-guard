<script setup lang="ts">
import { t } from "@shared/i18n";
import type { BackendView, BlacklistType, LogStorageStats, RequestLogRecord } from "@shared/types";
import {
  ChevronRight,
  Download,
  Eye,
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
  formatLatencyMs,
  formatTime,
  requestUrlOf,
} from "../format";
import RequestLogDetail from "./RequestLogDetail.vue";
import ConfirmDialog from "./ui/ConfirmDialog.vue";
import EmptyState from "./ui/EmptyState.vue";
import MobileCard from "./ui/MobileCard.vue";
import { useTablePageSize } from "../tablePageSize";
import UiButton from "./ui/UiButton.vue";
import UiDialog from "./ui/UiDialog.vue";
import UiPageLoading from "./ui/UiPageLoading.vue";
import DataTable from "./ui/DataTable.vue";
import type { DataTableColumn } from "./ui/dataTable";
import UiPagination from "./ui/UiPagination.vue";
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

const RANGE_OPTIONS = computed(() => [
  { value: "", label: t("全部时间") },
  { value: "1h", label: t("近 1 小时") },
  { value: "24h", label: t("近 24 小时") },
  { value: "7d", label: t("近 7 天") },
  { value: "30d", label: t("近 30 天") },
]);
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
  { value: "", label: t("全部后端") },
  ...(props.backends ?? []).map((backend) => ({
    value: String(backend.id),
    label: backend.name || t("后端 #{id}", { id: backend.id }),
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

const logColumns = computed<DataTableColumn<RequestLogRecord>[]>(() => [
  {
    key: "time",
    label: t("时间"),
    width: 128,
    tabletWidth: 112,
    maxWidth: 136,
    grow: 0.08,
    tdClass: "mono text-[11.5px] whitespace-nowrap text-ink-3",
    mobileWidth: 76,
  },
  {
    key: "ip",
    label: t("客户端 IP"),
    tdClass: "min-w-0",
    minWidth: 120,
    tabletMinWidth: 112,
    maxWidth: 180,
    grow: 0.6,
    mobileWidth: 88,
  },
  {
    key: "status",
    label: t("处理结果"),
    tdClass: "whitespace-nowrap",
    width: 188,
    tabletWidth: 188,
    maxWidth: 206,
    grow: 0.25,
    mobileWidth: 104,
  },
  {
    key: "requestUrl",
    label: t("请求地址"),
    minWidth: 156,
    tabletMinWidth: 136,
    maxWidth: 420,
    grow: 2.2,
    thClass: "hidden md:table-cell",
    tdClass: "hidden min-w-0 md:table-cell",
  },
  {
    key: "subIds",
    label: t("订阅 ID"),
    minWidth: 150,
    maxWidth: 210,
    grow: 0.45,
    thClass: "hidden min-[1680px]:table-cell",
    tdClass: "hidden min-w-0 min-[1680px]:table-cell",
  },
  {
    key: "subUrl",
    label: t("上游订阅地址"),
    minWidth: 208,
    maxWidth: 360,
    grow: 1.6,
    thClass: "hidden xl:table-cell",
    tdClass: "hidden min-w-0 xl:table-cell",
  },
  {
    key: "target",
    label: t("格式"),
    width: 80,
    maxWidth: 96,
    grow: 0.15,
    thClass: "hidden min-[1440px]:table-cell",
    tdClass: "mono hidden whitespace-nowrap text-ink-2 min-[1440px]:table-cell",
  },
  {
    key: "latency",
    label: t("耗时"),
    align: "right",
    width: 88,
    maxWidth: 104,
    grow: 0.15,
    thClass: "hidden min-[1440px]:table-cell",
    tdClass: "mono hidden whitespace-nowrap text-ink-2 min-[1440px]:table-cell",
  },
  {
    key: "actions",
    label: t("操作"),
    align: "right",
    fixed: "right",
    tdClass: "whitespace-nowrap",
    width: 172,
    tabletWidth: 172,
    maxWidth: 188,
    grow: 0.08,
  },
]);

const actionOptions = computed(() => [
  { value: "", label: t("全部结果") },
  { value: "allow", label: t("放行") },
  { value: "block", label: t("黑名单拦截") },
  { value: "ratelimit", label: t("限流") },
  { value: "error", label: t("后端异常") },
]);

const items = ref<RequestLogRecord[]>([]);
const total = ref(0);
const storage = ref<LogStorageStats | null>(null);
const page = ref(1);
const pageSize = useTablePageSize();
const loading = ref(true);
const ready = ref(false);
const selected = ref<RequestLogRecord | null>(null);
const detailOpen = ref(false);
const liveEnabled = ref(true);
const sseConnected = ref(false);
const confirmClearOpen = ref(false);
const clearing = ref(false);
const showAdvanced = ref(false);
let eventSource: EventSource | null = null;

function cacheMeta(status: string | null): { label: string; className: string } | null {
  if (status === "hit") return { label: t("缓存命中"), className: "st-pill--ok" };
  if (status === "coalesced") return { label: t("请求合并"), className: "st-pill--accent" };
  if (status === "stale") return { label: t("过期缓存兜底"), className: "st-pill--warn" };
  return null;
}

function cacheTone(status: string | null): string {
  if (status === "hit") return "text-ok";
  if (status === "coalesced") return "text-brand-text";
  if (status === "stale") return "text-warn";
  return "";
}

function formatShortTime(ts: number): string {
  return formatTime(ts).slice(0, 11);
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
  if (!liveEnabled.value) return t("已暂停实时更新");
  return sseConnected.value ? t("实时更新中") : t("连接中...");
});

const liveShortLabel = computed(() => {
  if (!liveEnabled.value) return t("已暂停");
  return sseConnected.value ? t("更新中") : t("连接中");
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
      pageSize: pageSize.value,
    });
    if (seq !== fetchSeq) return;
    items.value = res.items;
    total.value = res.total;
    void ensureIpGeo(res.items.map((item) => item.clientIp));
  } catch (err) {
    if (seq !== fetchSeq) return;
    emit(
      "notify",
      t("加载日志失败：{reason}", {
        reason: err instanceof Error ? err.message : t("未知错误"),
      }),
      "err",
    );
  } finally {
    if (seq === fetchSeq) loading.value = false;
  }
}

function applyFilters() {
  Object.assign(appliedFilters, normalizedFilters(filters));
  void fetchLogs(1);
}

function onPageChange(next: number) {
  if (next === page.value) return;
  void fetchLogs(next);
}

function onPageSizeChange(next: number) {
  pageSize.value = next;
  page.value = 1;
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
      log.path,
      log.queryRaw,
      requestUrlOf(log),
      ...log.subIds,
      ...log.subUrls,
      ...log.subDomains,
      log.backendName ?? "",
      log.errorMessage ?? "",
      log.shortCode ?? "",
      log.resolvedUrl ?? "",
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
          items.value = [log, ...items.value].slice(0, pageSize.value);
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

function applyPresetFilter(preset: NonNullable<typeof props.presetFilter>) {
  filters.q = "";
  filters.ip = preset.ip ?? "";
  filters.subId = preset.subId ?? "";
  filters.domain = preset.domain ?? "";
  filters.target = preset.target ?? "";
  filters.action = "";
  Object.assign(appliedFilters, normalizedFilters(filters));
  emit("consumePreset");
}

watch(
  () => props.presetFilter,
  (preset) => {
    if (!preset) return;
    applyPresetFilter(preset);
    void fetchLogs(1);
  },
);

function openDetail(log: RequestLogRecord) {
  selected.value = log;
  detailOpen.value = true;
}

function closeDetail() {
  detailOpen.value = false;
}

// 等待关闭过渡结束再清空详情数据，避免关闭动画中内容提前消失
function onDetailClosed() {
  if (!detailOpen.value) selected.value = null;
}

function requestClearLogs() {
  confirmClearOpen.value = true;
}

async function confirmClearLogs() {
  clearing.value = true;
  try {
    const res = await api.pruneLogs();
    emit("notify", t("已清空 {count} 条日志", { count: res.deleted }), "ok");
    detailOpen.value = false;
    selected.value = null;
    confirmClearOpen.value = false;
    fetchLogs(1);
    loadStorage();
  } catch (err) {
    emit(
      "notify",
      t("清空失败：{reason}", {
        reason: err instanceof Error ? err.message : t("未知错误"),
      }),
      "err",
    );
  } finally {
    clearing.value = false;
  }
}

function downloadExport(format: "csv" | "json") {
  const href = api.exportLogsUrl(appliedApiParams(), format);
  window.open(href, "_blank");
}

async function initialize() {
  if (props.presetFilter) applyPresetFilter(props.presetFilter);
  await Promise.allSettled([fetchLogs(1), loadStorage()]);
  if (liveEnabled.value) connectSse();
  ready.value = true;
}

onMounted(() => {
  void initialize();
});

onBeforeUnmount(() => {
  disconnectSse();
});
</script>

<template>
  <div class="st-page st-page--fill st-page--list">
    <UiPageLoading v-if="!ready" :label="t('正在加载请求日志...')" />
    <template v-else>
    <!-- Toolbar: filters + log actions -->
    <form class="st-card st-toolbar-card" @submit.prevent="applyFilters">
      <div class="flex flex-wrap items-end gap-2">
        <div class="st-logs-filter-top">
          <div class="flex w-full items-end gap-2 sm:contents">
            <label class="st-filter-field min-w-0 flex-1 sm:min-w-[240px]">
              <span class="st-filter-label">{{ t("关键词") }}</span>
              <el-input
                v-model="filters.q"
                :placeholder="t('IP、URL、订阅 ID、短码或错误信息')"
                clearable
              >
                <template #prefix>
                  <Search class="h-3.5 w-3.5" />
                </template>
              </el-input>
            </label>
            <UiButton
              :aria-expanded="showAdvanced"
              aria-controls="log-advanced-filters"
              @click="showAdvanced = !showAdvanced"
              variant="quiet"
              size="sm"
              class="st-logs-adv-toggle shrink-0 px-3 sm:hidden"
            >
              <SlidersHorizontal class="h-3.5 w-3.5" />
              {{ showAdvanced ? t("收起") : t("更多筛选") }}
              <span
                v-if="extraFilterCount > 0"
                class="rounded-full bg-brand-soft px-1.5 py-0.5 font-mono text-[11px] font-semibold text-brand-text"
              >
                {{ extraFilterCount }}
              </span>
            </UiButton>
          </div>
          <div
            id="log-advanced-filters"
            class="st-mobile-reveal"
            :class="{ 'is-open': showAdvanced }"
          >
            <div class="st-mobile-reveal__inner">
              <div class="st-mobile-reveal__content">
                <label class="st-filter-field w-[calc(50%-0.25rem)] sm:w-[142px]">
                  <span class="st-filter-label">{{ t("客户端 IP") }}</span>
                  <el-input v-model="filters.ip" :placeholder="t('例如 1.1.1.1')" class="mono" />
                </label>
                <label class="st-filter-field w-[calc(50%-0.25rem)] sm:w-[142px]">
                  <span class="st-filter-label">{{ t("订阅 ID") }}</span>
                  <el-input v-model="filters.subId" :placeholder="t('订阅 ID')" class="mono" />
                </label>
                <label class="st-filter-field w-[calc(50%-0.25rem)] sm:w-[152px]">
                  <span class="st-filter-label">{{ t("订阅域名") }}</span>
                  <el-input v-model="filters.domain" placeholder="sub.example.com" class="mono" />
                </label>
                <label class="st-filter-field w-[calc(50%-0.25rem)] sm:w-[118px]">
                  <span class="st-filter-label">{{ t("目标格式") }}</span>
                  <el-input v-model="filters.target" placeholder="clash" class="mono" />
                </label>
                <div class="st-filter-field w-[calc(50%-0.25rem)] sm:w-[142px]">
                  <span class="st-filter-label">{{ t("后端") }}</span>
                  <UiSelect v-model="filters.backendId" :options="backendOptions" :aria-label="t('按后端筛选')" />
                </div>
                <div class="st-filter-field w-[calc(50%-0.25rem)] sm:w-[128px]">
                  <span class="st-filter-label">{{ t("时间范围") }}</span>
                  <UiSelect v-model="filters.range" :options="RANGE_OPTIONS" :aria-label="t('按时间范围筛选')" />
                </div>
              </div>
            </div>
          </div>
        </div>
        <div class="flex w-full items-end gap-2 sm:contents">
          <div class="st-filter-field min-w-0 flex-1 sm:w-[136px] sm:flex-none">
            <span class="st-filter-label">{{ t("处理结果") }}</span>
            <UiSelect v-model="filters.action" :options="actionOptions" :aria-label="t('按请求结果筛选')" />
          </div>
          <div class="flex shrink-0 items-center gap-1.5 sm:gap-2">
            <UiButton type="submit" :title="hasUnappliedFilters ? t('筛选条件已修改，点击筛选生效') : t('应用筛选条件')" variant="primary" size="sm" class="px-3">
              <span
                v-if="hasUnappliedFilters"
                class="h-1.5 w-1.5 rounded-full bg-warn"
                aria-hidden="true"
              />
              {{ t("筛选") }}
            </UiButton>
            <UiButton @click="resetFilters" variant="ghost" size="sm" class="px-2.5">
              {{ t("重置") }}
            </UiButton>
          </div>
        </div>
        <div class="st-toolbar-actions st-log-actions flex w-full flex-wrap items-center gap-2 sm:ml-auto sm:w-auto sm:self-stretch">
          <UiButton
            :title="liveEnabled ? t('点击暂停实时更新') : t('点击恢复实时更新')"
            :class="{ 'st-live-btn--on': liveEnabled }"
            @click="liveEnabled = !liveEnabled"
            variant="quiet"
            size="sm"
            class="st-log-live gap-1.5 px-2.5 sm:gap-2 sm:px-3"
          >
            <span class="st-dot" :class="liveDotClass" />
            <span class="hidden sm:inline">{{ liveLabel }}</span>
            <span class="sm:hidden">{{ liveShortLabel }}</span>
          </UiButton>
          <UiButton
            :title="t('按当前筛选条件导出全部匹配日志（CSV）')"
            :aria-label="t('导出 CSV')"
            @click="downloadExport('csv')"
            variant="quiet"
            size="sm"
            class="st-log-action st-log-action--label px-2.5 sm:px-3"
          >
            <Download class="hidden h-3.5 w-3.5 sm:block" />
            <span class="sm:hidden">CSV</span>
            <span class="hidden sm:inline">{{ t("导出 CSV") }}</span>
          </UiButton>
          <UiButton
            :title="t('按当前筛选条件导出全部匹配日志（JSON）')"
            :aria-label="t('导出 JSON')"
            @click="downloadExport('json')"
            variant="quiet"
            size="sm"
            class="st-log-action st-log-action--label px-2.5 sm:px-3"
          >
            <Download class="hidden h-3.5 w-3.5 sm:block" />
            <span class="sm:hidden">JSON</span>
            <span class="hidden sm:inline">{{ t("导出 JSON") }}</span>
          </UiButton>
          <UiButton
            :title="t('清空全部请求日志')"
            :aria-label="t('清空日志')"
            @click="requestClearLogs"
            variant="danger-quiet"
            size="sm"
            class="st-log-action st-log-action--icon px-2.5 sm:px-3"
          >
            <Trash2 class="h-3.5 w-3.5" />
            <span class="hidden sm:inline">{{ t("清空") }}</span>
          </UiButton>
          <UiButton
            :title="t('刷新日志')"
            :aria-label="t('刷新日志')"
            :disabled="loading"
            @click="fetchLogs(page)"
            variant="quiet"
            size="sm"
            class="st-log-action st-log-action--icon px-2.5 sm:px-3"
          >
            <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': loading }" />
            <span class="hidden sm:inline">{{ t("刷新") }}</span>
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
        {{ t("请求日志") }}
        <strong class="mono font-semibold text-ink">{{ storage.totalLogs.toLocaleString() }}</strong> {{ t("条") }}
      </span>
      <span>
        {{ t("保留策略") }}
        <strong class="mono font-semibold text-ink">{{ storage.retentionDays }}</strong> {{ t("天 · 最多") }}
        <strong class="mono font-semibold text-ink">{{ storage.maxRows.toLocaleString() }}</strong> {{ t("条") }}
      </span>
      <span>{{ t("自动清理：每 {interval}", { interval: formatInterval(storage.cleanupIntervalSec) }) }}</span>
      <span>
        {{ t("最早记录") }}
        <span class="mono text-ink-2">{{ storage.oldestTs ? formatTime(storage.oldestTs) : "—" }}</span>
      </span>
      <span>
        {{ t("最新记录") }}
        <span class="mono text-ink-2">{{ storage.newestTs ? formatTime(storage.newestTs) : "—" }}</span>
      </span>
      <span>
        {{ t("数据库占用") }} <span class="mono text-ink-2">{{ formatBytes(storage.databaseBytes) }}</span>
      </span>
      <span v-if="storage.expiredLogs > 0" class="font-medium text-warn">
        {{ t("超过保留期待清理 {count} 条", { count: storage.expiredLogs.toLocaleString() }) }}
      </span>
      <span v-if="storage.overLimitLogs > 0" class="font-medium text-warn">
        {{ t("超出条数上限待清理 {count} 条", { count: storage.overLimitLogs.toLocaleString() }) }}
      </span>
    </div>

    <!-- Table -->
    <div class="st-card st-table-card overflow-hidden">
      <DataTable
        :columns="logColumns"
        :rows="items"
        :row-key="(row, index) => row.id ?? index"
        :label="t('请求日志')"
        :loading="loading && items.length === 0"
        :skeleton-rows="6"
        :empty="!loading && items.length === 0"
        fill
        clickable-rows
        row-class="group"
        column-resize-key="logs"
        @row-click="openDetail"
      >
        <template #cell-time="{ row }">
          <span class="sm:hidden">{{ formatClock(row.ts) }}</span>
          <span class="hidden sm:inline">{{ formatTime(row.ts) }}</span>
        </template>
        <template #cell-ip="{ row }">
          <div class="mono break-all text-[12.5px] font-medium text-ink">{{ row.clientIp }}</div>
          <div
            v-if="ipGeoText(row.clientIp)"
            class="mt-0.5 truncate text-[11px] text-ink-3"
            :title="ipGeoText(row.clientIp)"
          >
            {{ ipGeoText(row.clientIp) }}
          </div>
        </template>
        <template #cell-status="{ row }">
          <div class="st-table-status">
            <el-tag
              class="st-pill st-pill--dot"
              :class="ACTION_META[row.action].className"
              :title="ACTION_META[row.action].label + ' ' + row.statusCode"
            >
              {{ ACTION_META[row.action].label }}
              <span class="mono font-normal opacity-70">{{ row.statusCode }}</span>
            </el-tag>
            <span v-if="row.failover || cacheMeta(row.cacheStatus)" class="st-table-status__sub">
              <span v-if="row.failover" :title="t('自动切换：共尝试了 {count} 个后端', { count: row.attemptCount })">
                {{ t("切换×{count}", { count: row.attemptCount }) }}
              </span>
              <span v-if="cacheMeta(row.cacheStatus)" :class="cacheTone(row.cacheStatus)">
                {{ cacheMeta(row.cacheStatus)!.label }}
              </span>
            </span>
          </div>
        </template>
        <template #cell-requestUrl="{ row }">
          <div class="min-w-0">
            <div class="flex min-w-0 items-center gap-1.5">
              <span class="mono shrink-0 text-[11px] text-ink-3">{{ row.method }}</span>
              <el-tag v-if="row.shortCode" class="st-pill st-pill--accent st-pill--compact shrink-0">{{ t("短链") }}</el-tag>
              <span class="mono truncate text-ink" :title="row.resolvedUrl || requestUrlOf(row)">{{ requestUrlOf(row) }}</span>
            </div>
            <div
              v-if="row.resolvedUrl"
              class="mono mt-0.5 truncate text-[11px] text-ink-3"
              :title="row.resolvedUrl"
            >
              → {{ row.resolvedUrl }}
            </div>
          </div>
        </template>
        <template #cell-subIds="{ row }">
          <div v-if="row.subIds.length > 0" class="flex flex-wrap items-center gap-1">
            <el-tag v-for="id in row.subIds.slice(0, 2)" :key="id" class="st-id-chip mono">{{ id }}</el-tag>
            <span v-if="row.subIds.length > 2" class="text-[11px] text-ink-3">
              +{{ row.subIds.length - 2 }}
            </span>
          </div>
          <span v-else class="text-ink-3">—</span>
        </template>
        <template #cell-subUrl="{ row }">
          <div v-if="row.subUrls.length > 0" class="min-w-0">
            <div class="truncate">
              <span class="mono text-ink">{{ row.subDomains[0] || row.subUrls[0] }}</span>
              <span v-if="row.subUrls.length > 1" class="ml-1 text-[11px] text-ink-3">
                {{ t("等 {count} 条", { count: row.subUrls.length }) }}
              </span>
            </div>
            <div class="mono truncate text-[11px] text-ink-3">{{ row.subUrls[0] }}</div>
          </div>
          <span v-else class="text-ink-3">—</span>
        </template>
        <template #cell-target="{ row }">{{ row.target || "—" }}</template>
        <template #cell-latency="{ row }">{{ formatLatencyMs(row.latencyMs) }}</template>
        <template #cell-actions="{ row }">
          <div class="st-table-cell-actions">
            <UiButton
              variant="ghost"
              size="sm"
              :title="t('查看详情')"
              :aria-label="t('查看详情')"
              @click.stop="openDetail(row)"
            >
              <Eye class="h-3.5 w-3.5" />
              {{ t("详情") }}
            </UiButton>
            <UiButton
              variant="danger-quiet"
              size="sm"
              :title="t('将该 IP 加入黑名单')"
              :aria-label="t('将该 IP 加入黑名单')"
              @click.stop="emit('quickBan', { type: 'ip', pattern: row.clientIp, reason: t('来自日志 #{id}', { id: row.id }) })"
            >
              <ShieldBan class="h-3.5 w-3.5" />
              {{ t("拉黑") }}
            </UiButton>
          </div>
        </template>
        <template #mobile="{ row }">
          <MobileCard
            clickable
            :active="selected?.id === row.id"
            :aria-label="t('查看请求详情')"
            @click="openDetail(row)"
          >
            <template #title>
              <el-tag class="st-pill st-pill--dot" :class="ACTION_META[row.action].className">
                {{ ACTION_META[row.action].label }}
                <span class="mono font-normal opacity-70">{{ row.statusCode }}</span>
              </el-tag>
              <el-tag v-if="row.shortCode" class="st-pill st-pill--accent st-pill--compact">
                {{ t("短链 {code}", { code: row.shortCode }) }}
              </el-tag>
            </template>
            <template #aside>
              <span class="mono" :title="formatTime(row.ts)">{{ formatShortTime(row.ts) }}</span>
              <ChevronRight class="h-4 w-4 shrink-0" aria-hidden="true" />
            </template>
            <template #subtitle>
              <span class="block truncate">
                <span class="mono font-semibold text-ink-2">{{ row.clientIp }}</span>
                <span v-if="ipGeoText(row.clientIp)"> · {{ ipGeoText(row.clientIp) }}</span>
                <span v-if="row.failover" class="font-medium text-warn"> · {{ t("切换×{count}", { count: row.attemptCount }) }}</span>
                <span v-if="cacheMeta(row.cacheStatus)"> · {{ cacheMeta(row.cacheStatus)!.label }}</span>
              </span>
            </template>
            <div class="st-mcard-request">
              <span class="st-mcard-method">{{ row.method }}</span>
              <span class="st-mcard-url flex-1" :title="row.resolvedUrl || requestUrlOf(row)">
                {{ requestUrlOf(row) }}
              </span>
            </div>
            <div class="st-mcard-facts">
              <span class="st-mcard-facts__item">{{ t("格式") }} <span class="mono">{{ row.target || "—" }}</span></span>
              <span class="st-mcard-facts__item">{{ t("耗时") }} <span class="mono">{{ formatLatencyMs(row.latencyMs) }}</span></span>
              <span class="st-mcard-facts__item">
                {{ t("订阅") }} <span class="mono">{{ row.subDomains[0] || row.subIds[0] || "—" }}</span>
              </span>
            </div>
            <template #footer>
              <UiButton variant="quiet" size="sm" @click="openDetail(row)">
                <Eye class="h-3.5 w-3.5" />
                {{ t("查看详情") }}
              </UiButton>
              <UiButton
                variant="danger-quiet"
                size="sm"
                @click="emit('quickBan', { type: 'ip', pattern: row.clientIp, reason: t('来自日志 #{id}', { id: row.id }) })"
              >
                <ShieldBan class="h-3.5 w-3.5" />
                {{ t("加入黑名单") }}
              </UiButton>
            </template>
          </MobileCard>
        </template>
        <template #empty>
          <EmptyState :icon="Inbox" :title="t('暂无匹配的请求日志')" :description="t('调整筛选条件，或等待新请求')" />
        </template>
      </DataTable>

      <!-- Pagination -->
      <UiPagination
        :total="total"
        :page="page"
        :page-size="pageSize"
        :unit="t('条记录')"
        :disabled="loading"
        @update:page="onPageChange"
        @update:page-size="onPageSizeChange"
      />
    </div>

    <!-- Detail modal -->
    <UiDialog
      :open="detailOpen"
      size="xl"
      :title="selected ? t('请求详情 #{id}', { id: selected.id }) : t('请求详情')"
      :description="selected ? formatFullTime(selected.ts) : undefined"
      @update:open="detailOpen = $event"
      @closed="onDetailClosed"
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
            :title="t('将客户端 IP 加入黑名单')"
            @click="
              selected &&
                emit('quickBan', {
                  type: 'ip',
                  pattern: selected.clientIp,
                  reason: t('来自日志 #{id}', { id: selected.id }),
                })
            "
          >
            <ShieldBan class="h-3.5 w-3.5" />
            {{ t("封禁该 IP") }}
          </UiButton>
          <UiButton variant="quiet" size="sm" @click="closeDetail">{{ t("关闭") }}</UiButton>
        </div>
      </template>
    </UiDialog>

    <ConfirmDialog
      :open="confirmClearOpen"
      :title="t('清空全部请求日志')"
      :message="t('确认清空全部请求日志？日志删除后无法恢复，订阅快照、黑名单、后端和系统设置不受影响。')"
      :confirm-label="t('清空请求日志')"
      :loading="clearing"
      @update:open="confirmClearOpen = $event"
      @confirm="confirmClearLogs"
    />
    </template>
  </div>
</template>
