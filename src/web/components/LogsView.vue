<script setup lang="ts">
import type { BlacklistType, LogStorageStats, RequestLogRecord } from "@shared/types";
import {
  ChevronLeft,
  ChevronRight,
  Copy,
  Download,
  Inbox,
  RefreshCw,
  Search,
  ShieldBan,
  SlidersHorizontal,
  Trash2,
} from "lucide-vue-next";
import { computed, onBeforeUnmount, onMounted, reactive, ref, watch } from "vue";
import { api } from "../api";
import { copyToClipboard } from "../clipboard";
import { ensureIpGeo, ipGeoText } from "../ipGeo";
import {
  ACTION_META,
  BLACKLIST_TYPE_META,
  formatBytes,
  formatClock,
  formatExpireUnix,
  formatFullTime,
  formatInterval,
  formatTime,
} from "../format";
import ConfirmDialog from "./ui/ConfirmDialog.vue";
import EmptyState from "./ui/EmptyState.vue";
import UiButton from "./ui/UiButton.vue";
import UiDialog from "./ui/UiDialog.vue";
import UiSelect from "./ui/UiSelect.vue";

const props = defineProps<{
  presetFilter?: { ip?: string; domain?: string; subId?: string; target?: string } | null;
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
};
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
  };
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

function outcomeLabel(outcome: string): string {
  const map: Record<string, string> = {
    success: "成功",
    client_error: "请求有误",
    http_5xx: "后端异常",
    rate_limited: "后端请求过多",
    timeout: "超时",
    connect_error: "连接失败",
    body_error: "返回内容读取失败",
  };
  return map[outcome] ?? outcome;
}

function outcomeTone(outcome: string): string {
  if (outcome === "success") return "st-pill--ok";
  if (outcome === "client_error") return "";
  if (outcome === "rate_limited") return "st-pill--warn";
  return "st-pill--danger";
}

function cacheMeta(status: string | null): { label: string; className: string } | null {
  if (status === "hit") return { label: "使用缓存", className: "st-pill--ok" };
  if (status === "coalesced") return { label: "同时请求合并", className: "st-pill--accent" };
  if (status === "stale") return { label: "使用过期缓存", className: "st-pill--warn" };
  return null;
}

const extraFilterCount = computed(
  () =>
    [filters.ip, filters.subId, filters.domain, filters.target].filter((v) => v.trim() !== "").length,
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
      ...appliedFilters,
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

async function copyText(text: string) {
  try {
    await copyToClipboard(text);
    emit("notify", "已复制到剪贴板", "ok");
  } catch {
    emit("notify", "复制失败，请手动选中复制", "err");
  }
}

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
  const href = api.exportLogsUrl({ ...appliedFilters }, format);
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
      <div class="flex flex-wrap items-center gap-2">
        <div class="flex w-full items-center gap-2 sm:contents">
          <div class="relative min-w-0 flex-1 sm:min-w-[200px]">
            <Search
              class="pointer-events-none absolute top-1/2 left-3 h-3.5 w-3.5 -translate-y-1/2 text-ink-3"
            />
            <input
              v-model="filters.q"
              type="text"
              placeholder="搜索 IP、订阅地址或订阅 ID"
              class="field pl-9"
            />
          </div>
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
              ? 'flex w-full flex-wrap items-center gap-2 sm:contents'
              : 'hidden sm:contents'
          "
        >
          <input
            v-model="filters.ip"
            type="text"
            placeholder="客户端 IP"
            class="field mono w-[calc(50%-0.25rem)] sm:w-[138px]"
          />
          <input
            v-model="filters.subId"
            type="text"
            placeholder="订阅 ID"
            class="field mono w-[calc(50%-0.25rem)] sm:w-[138px]"
          />
          <input
            v-model="filters.domain"
            type="text"
            placeholder="订阅域名"
            class="field mono w-[calc(50%-0.25rem)] sm:w-[148px]"
          />
          <input
            v-model="filters.target"
            type="text"
            placeholder="转换格式"
            class="field mono w-[calc(50%-0.25rem)] sm:w-[112px]"
          />
        </div>
        <div class="flex w-full items-center gap-2 sm:contents">
          <div class="min-w-0 flex-1 sm:w-[132px] sm:flex-none">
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
        <div class="flex w-full flex-wrap items-center gap-2 sm:ml-auto sm:w-auto">
          <UiButton :title="liveEnabled ? '点击暂停实时更新' : '点击恢复实时更新'" :class="{ 'st-live-btn--on': liveEnabled }" @click="liveEnabled = !liveEnabled" variant="quiet" size="sm" class="gap-1.5 px-2.5 sm:gap-2 sm:px-3">
            <span class="st-dot" :class="liveDotClass" />
            {{ liveLabel }}
          </UiButton>
          <UiButton
            title="按当前筛选条件导出，最多包含最近 5000 条匹配日志"
            @click="downloadExport('csv')"
            variant="quiet"
            size="sm"
            class="px-2.5 sm:px-3"
          >
            <Download class="h-3.5 w-3.5" />
            导出 CSV
          </UiButton>
          <UiButton
            title="按当前筛选条件导出，最多包含最近 5000 条匹配日志"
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
      class="st-log-meta flex flex-wrap items-center gap-x-4 gap-y-1 text-[11.5px] text-ink-3"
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
              @click="selected = row"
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
      <div v-if="selected" class="space-y-6 text-xs">
          <!-- Status row -->
          <div class="flex flex-wrap items-center gap-2">
            <span class="st-pill st-pill--dot" :class="ACTION_META[selected.action].className">
              {{ ACTION_META[selected.action].label }}
              <span class="mono font-normal opacity-70">{{ selected.statusCode }}</span>
            </span>
            <span class="st-pill">
              耗时 <span class="mono text-ink">{{ selected.latencyMs }} ms</span>
            </span>
            <span class="st-pill">
              返回大小 <span class="mono text-ink">{{ formatBytes(selected.responseBytes) }}</span>
            </span>
            <span v-if="selected.backendName" class="st-pill">
              后端 <span class="text-ink">{{ selected.backendName }}</span>
            </span>
            <span
              v-if="selected.cacheStatus && cacheMeta(selected.cacheStatus)"
              class="st-pill"
              :class="cacheMeta(selected.cacheStatus)!.className"
            >
              {{ cacheMeta(selected.cacheStatus)!.label }}
            </span>
            <span
              v-if="selected.responseKind === 'subscription'"
              class="st-pill st-pill--dot st-pill--ok"
              title="根据后端返回的状态码、响应头和内容识别为订阅配置"
            >
              订阅响应
            </span>
            <span
              v-else-if="selected.responseKind === 'other'"
              class="st-pill st-pill--dot"
              title="后端返回了响应，但不包含订阅流量头或可识别的订阅配置内容"
            >
              非订阅响应
            </span>
          </div>

          <!-- Attempt chain -->
          <section v-if="selected.attempts && selected.attempts.length > 0" class="space-y-2.5">
            <p class="st-rule-title">尝试过程（共 {{ selected.attempts.length }} 次）</p>
            <div class="space-y-1.5">
              <div
                v-for="(attempt, idx) in selected.attempts"
                :key="idx"
                class="flex flex-wrap items-center gap-2 rounded-field border border-line bg-soft px-3 py-2"
              >
                <span class="mono text-[10px] text-ink-3">#{{ idx + 1 }}</span>
                <span class="font-medium text-ink">{{ attempt.backendName }}</span>
                <span class="st-pill st-pill--dot" :class="outcomeTone(attempt.outcome)">
                  {{ outcomeLabel(attempt.outcome) }}
                </span>
                <span v-if="attempt.status" class="mono text-ink-2">{{ attempt.status }}</span>
                <span class="mono text-ink-3">{{ attempt.latencyMs }} ms</span>
                <span
                  v-if="attempt.error"
                  class="min-w-0 flex-1 truncate text-[11px] text-danger"
                  :title="attempt.error"
                >
                  {{ attempt.error }}
                </span>
              </div>
            </div>
          </section>

          <!-- Matched rule -->
          <div
            v-if="selected.matchedRuleValue"
            class="rounded-card border border-danger/25 bg-danger-soft p-4"
          >
            <div class="font-medium text-danger">被黑名单规则 #{{ selected.matchedRuleId }} 拦截</div>
            <div class="st-code-block mt-2 !border-transparent !bg-transparent !px-0 !py-0 text-ink">
              [{{ selected.matchedRuleType ? (BLACKLIST_TYPE_META[selected.matchedRuleType]?.label ?? selected.matchedRuleType) : "规则" }}]
              {{ selected.matchedRuleValue }}
            </div>
          </div>

          <!-- Basic info -->
          <section class="space-y-2.5">
            <p class="st-rule-title">基本信息</p>
            <dl class="space-y-2.5 rounded-card border border-line bg-soft p-4">
              <div class="flex items-start justify-between gap-4">
                <dt class="shrink-0 text-ink-3">客户端 IP</dt>
                <dd class="min-w-0 text-right">
                  <div class="mono break-all text-ink">{{ selected.clientIp }}</div>
                  <div v-if="ipGeoText(selected.clientIp)" class="mt-0.5 break-all text-[11px] text-ink-3">
                    {{ ipGeoText(selected.clientIp) }}
                  </div>
                </dd>
              </div>
              <div class="flex items-start justify-between gap-4">
                <dt class="shrink-0 text-ink-3">请求路径</dt>
                <dd class="mono min-w-0 text-right break-all text-ink">
                  {{ selected.method }} {{ selected.path }}
                </dd>
              </div>
              <div class="flex items-start justify-between gap-4">
                <dt class="shrink-0 text-ink-3">转换格式</dt>
                <dd class="mono text-ink">{{ selected.target || "—" }}</dd>
              </div>
              <div
                v-if="selected.queryRaw && selected.responseKind !== 'subscription'"
                class="flex items-start justify-between gap-4"
              >
                <dt class="shrink-0 text-ink-3">请求查询</dt>
                <dd class="mono min-w-0 text-right break-all text-ink-2">
                  {{ selected.queryRaw }}
                </dd>
              </div>
              <div class="flex items-start justify-between gap-4">
                <dt class="shrink-0 text-ink-3">客户端标识（User-Agent）</dt>
                <dd class="mono min-w-0 text-right break-all text-ink">
                  {{ selected.userAgent || "—" }}
                </dd>
              </div>
            </dl>
          </section>

          <!-- Sub IDs -->
          <section class="space-y-2.5">
            <p class="st-rule-title">订阅 ID（{{ selected.subIds.length }}）</p>
            <div v-if="selected.subIds.length > 0" class="space-y-1.5">
              <div
                v-for="id in selected.subIds"
                :key="id"
                class="flex items-center justify-between gap-2 rounded-field border border-line bg-soft px-3 py-2"
              >
                <span class="mono min-w-0 break-all text-ink">{{ id }}</span>
                <div class="flex shrink-0 items-center gap-0.5">
                  <button
                    type="button"
                    class="st-icon-btn h-7 w-7"
                    title="复制"
                    aria-label="复制订阅 ID"
                    @click="copyText(id)"
                  >
                    <Copy class="h-3.5 w-3.5" />
                  </button>
                  <button
                    type="button"
                    class="st-icon-btn st-icon-btn--danger h-7 w-7"
                    title="拉黑该订阅 ID"
                    aria-label="拉黑该订阅 ID"
                    @click="
                      emit('quickBan', { type: 'sub_id', pattern: id, reason: `来自日志 #${selected.id}` })
                    "
                  >
                    <ShieldBan class="h-3.5 w-3.5" />
                  </button>
                </div>
              </div>
            </div>
            <p v-else-if="selected.responseKind === 'other'" class="text-ink-3">
              没有识别到订阅 ID（后端返回未识别为订阅配置）
            </p>
            <p v-else class="text-ink-3">没有识别到订阅 ID</p>
          </section>

          <!-- Sub URLs -->
          <section class="space-y-2.5">
            <p class="st-rule-title">订阅地址（{{ selected.subUrls.length }}）</p>
            <div v-if="selected.subUrls.length > 0" class="space-y-2">
              <div
                v-for="u in selected.subUrls"
                :key="u"
                class="rounded-field border border-line bg-soft p-3"
              >
                <div class="mono break-all text-ink">{{ u }}</div>
                <div class="mt-2.5 flex flex-wrap items-center gap-1">
                  <UiButton @click="copyText(u)" variant="ghost" size="sm" class="h-7 px-2 text-[0.72rem]">
                    <Copy class="h-3 w-3" /> 复制地址
                  </UiButton>
                  <UiButton @click=" emit('quickBan', { type: 'url', pattern: u, reason: `来自日志 #${selected.id}` }) " variant="ghost" size="sm" class="h-7 px-2 text-[0.72rem] hover:text-danger">
                    <ShieldBan class="h-3 w-3" /> 拉黑该地址
                  </UiButton>
                </div>
              </div>
            </div>
            <p v-else-if="selected.responseKind === 'other'" class="text-ink-3">
              未记录订阅地址（后端返回未识别为订阅配置）
            </p>
            <p v-else class="text-ink-3">没有订阅地址参数</p>
          </section>

          <!-- Domains -->
          <section v-if="selected.subDomains.length > 0" class="space-y-2.5">
            <p class="st-rule-title">订阅域名</p>
            <div class="flex flex-wrap gap-1.5">
              <button
                v-for="d in selected.subDomains"
                :key="d"
                type="button"
                class="st-pill transition-colors hover:border-danger/35 hover:text-danger"
                title="点击拉黑该域名"
                @click="
                  emit('quickBan', { type: 'domain', pattern: d, reason: `来自日志 #${selected.id}` })
                "
              >
                <span class="mono">{{ d }}</span>
                <ShieldBan class="h-3 w-3 opacity-70" />
              </button>
            </div>
          </section>

          <!-- Remote config -->
          <section v-if="selected.configUrl" class="space-y-2.5">
            <p class="st-rule-title">远程配置地址</p>
            <div class="st-code-block bg-soft">{{ selected.configUrl }}</div>
          </section>

          <!-- Subscription userinfo -->
          <section v-if="selected.userinfo" class="space-y-2.5">
            <p class="st-rule-title">订阅流量信息</p>
            <div class="grid grid-cols-2 gap-3 rounded-card border border-line bg-soft p-4">
              <div>
                <div class="text-[10.5px] text-ink-3">上传</div>
                <div class="mono mt-0.5 text-ink">{{ formatBytes(selected.userinfo.upload ?? 0) }}</div>
              </div>
              <div>
                <div class="text-[10.5px] text-ink-3">下载</div>
                <div class="mono mt-0.5 text-ink">{{ formatBytes(selected.userinfo.download ?? 0) }}</div>
              </div>
              <div>
                <div class="text-[10.5px] text-ink-3">总量</div>
                <div class="mono mt-0.5 text-ink">{{ formatBytes(selected.userinfo.total ?? 0) }}</div>
              </div>
              <div>
                <div class="text-[10.5px] text-ink-3">到期</div>
                <div class="mono mt-0.5 text-ink">{{ formatExpireUnix(selected.userinfo.expire) }}</div>
              </div>
            </div>
          </section>

          <!-- Error -->
          <section v-if="selected.errorMessage" class="space-y-2.5">
            <p class="st-rule-title">响应 / 错误摘要</p>
            <pre
              class="mono rounded-field bg-danger-soft p-3 text-[11px] leading-relaxed break-all whitespace-pre-wrap text-danger"
            >{{ selected.errorMessage }}</pre>
          </section>
      </div>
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
