<script setup lang="ts">
import { localeTag, t } from "@shared/i18n";
import type {
  BlacklistType,
  RequestLogRecord,
  SubscriptionInsight,
} from "@shared/types";
import { Check, ChevronRight, Copy, Eye, Gauge, RefreshCw, Search, ShieldBan } from "lucide-vue-next";
import { computed, onMounted, ref, watch } from "vue";
import { api } from "../api";
import { copyToClipboard } from "../clipboard";
import { useCopyFeedback } from "../composables/useCopyFeedback";
import { ACTION_META, formatBytes, formatClock, formatFullTime, formatLatencyMs, formatShortTime, formatTime, formatTimeWindow } from "../format";
import { ensureIpGeo } from "../ipGeo";
import RequestLogDetail from "./RequestLogDetail.vue";
import DataTable from "./ui/DataTable.vue";
import EmptyState from "./ui/EmptyState.vue";
import MobileCard from "./ui/MobileCard.vue";
import type { DataTableColumn } from "./ui/dataTable";
import { useTableColumns } from "../tableColumns";
import { useTablePageSize } from "../tablePageSize";
import TableColumnFilter from "./ui/TableColumnFilter.vue";
import UiDialog from "./ui/UiDialog.vue";
import UiPageLoading from "./ui/UiPageLoading.vue";
import UiPagination from "./ui/UiPagination.vue";
import UiSelect from "./ui/UiSelect.vue";
import UiButton from "./ui/UiButton.vue";

const props = defineProps<{
  focusSubscriptionId?: string | null;
}>();

const emit = defineEmits<{
  consumeFocus: [];
  quickBan: [payload: { type: BlacklistType; pattern: string; reason: string }];
  notify: [msg: string, tone?: "ok" | "err"];
}>();

const { isCopied, markCopied } = useCopyFeedback();

const items = ref<SubscriptionInsight[]>([]);
const urlDialogItem = ref<SubscriptionInsight | null>(null);
const urlDialogOpen = ref(false);
const detailItem = ref<SubscriptionInsight | null>(null);
const detailOpen = ref(false);
const detailLog = ref<RequestLogRecord | null>(null);
const detailLogs = ref<RequestLogRecord[]>([]);
const detailActiveId = ref<number | null>(null);
const detailLoading = ref(false);
const detailError = ref("");
const detailLogsLoading = ref(false);
const detailLogsError = ref("");

function displayTitle(item: SubscriptionInsight): string {
  return item.subId || item.subUrls[0] || item.domains[0] || t("未知订阅");
}

const subscriptionColumnsAll = computed<DataTableColumn<SubscriptionInsight>[]>(() => [
  {
    key: "sub",
    label: t("订阅 / 域名"),
    fixed: "left",
    tdClass: "min-w-0 align-middle",
    minWidth: 200,
    mobileMinWidth: 144,
    tabletMinWidth: 168,
    maxWidth: 300,
    grow: 1.0,
  },
  {
    key: "url",
    label: t("订阅地址"),
    minWidth: 216,
    tabletMinWidth: 150,
    grow: 2.6,
    tdClass: "min-w-0 align-middle",
  },
  {
    key: "traffic",
    label: t("流量使用"),
    tdClass: "st-sub-traffic min-w-[90px] sm:min-w-[130px]",
    width: 148,
    mobileWidth: 94,
    tabletWidth: 132,
    maxWidth: 190,
    grow: 0.35,
  },
  {
    key: "expire",
    label: t("到期时间"),
    tdClass: "whitespace-nowrap",
    width: 144,
    mobileWidth: 104,
    tabletWidth: 132,
    maxWidth: 160,
    grow: 0.12,
  },
  {
    key: "requests",
    label: t("请求"),
    tdClass: "mono whitespace-nowrap text-ink",
    width: 86,
    tabletWidth: 80,
    maxWidth: 96,
    grow: 0.05,
  },
  {
    key: "nodes",
    label: t("节点"),
    tdClass: "mono whitespace-nowrap text-ink",
    width: 68,
    tabletWidth: 64,
    maxWidth: 78,
    grow: 0.05,
    defaultHidden: true,
  },
  {
    key: "lastSeen",
    label: t("最近出现"),
    tdClass: "mono whitespace-nowrap text-[11.5px] text-ink-3",
    width: 124,
    tabletWidth: 112,
    maxWidth: 142,
    grow: 0.1,
    defaultHidden: true,
  },
  {
    key: "actions",
    label: t("操作"),
    align: "right",
    fixed: "right",
    tdClass: "whitespace-nowrap",
    width: 172,
    tabletWidth: 160,
    maxWidth: 180,
    grow: 0.04,
  },
]);

const {
  visibleColumns: subscriptionColumns,
  hiddenColumns: subscriptionHiddenColumns,
  toggleColumn: toggleSubscriptionColumn,
  resetColumns: resetSubscriptionColumns,
  isDefaultColumns: subscriptionColumnsDefault,
} = useTableColumns("subscriptions", subscriptionColumnsAll);

let detailSeq = 0;
const loading = ref(true);
const ready = ref(false);
const query = ref("");
const statusFilter = ref("all");
const sortBy = ref("recent");
const STATUS_OPTIONS = computed(() => [
  { value: "all", label: t("全部状态") },
  { value: "expiring", label: t("7 天内到期") },
  { value: "expired", label: t("已过期") },
  { value: "lowTraffic", label: t("流量紧张") },
]);
const SORT_OPTIONS = computed(() => [
  { value: "recent", label: t("最近出现") },
  { value: "expire", label: t("到期由近到远") },
  { value: "traffic", label: t("流量使用最高") },
  { value: "requests", label: t("请求次数最多") },
]);
const SUBSCRIPTION_LIMIT = 500;
const DAY_MS = 86_400_000;
const hours = ref(24 * 30);
const HOURS_OPTIONS = computed(() => [
  { value: "24", label: t("近 24 小时") },
  { value: "168", label: t("近 7 天") },
  { value: "720", label: t("近 30 天") },
]);
const hoursValue = computed({
  get: () => String(hours.value),
  set: (value: string) => {
    hours.value = Number(value);
  },
});
const hoursLabel = computed(() => formatTimeWindow(hours.value));

function trafficRatio(item: SubscriptionInsight): number {
  if (item.total == null || item.total <= 0) return -1;
  const used = (item.upload ?? 0) + (item.download ?? 0);
  return used / item.total;
}

const filtered = computed(() => {
  const q = query.value.trim().toLowerCase();
  const now = Date.now();
  const result = items.value.filter((item) => {
    if (
      q &&
      !item.subId.toLowerCase().includes(q) &&
      !item.domains.some((d) => d.toLowerCase().includes(q)) &&
      !item.subUrls.some((u) => u.toLowerCase().includes(q))
    ) {
      return false;
    }
    if (statusFilter.value === "expiring") {
      if (item.expire == null || item.expire <= 0) return false;
      const left = item.expire * 1000 - now;
      return left > 0 && left <= 7 * DAY_MS;
    }
    if (statusFilter.value === "expired") {
      return item.expire != null && item.expire > 0 && item.expire * 1000 <= now;
    }
    if (statusFilter.value === "lowTraffic") {
      return trafficRatio(item) >= 0.8;
    }
    return true;
  });
  const sorted = [...result];
  if (sortBy.value === "expire") {
    const expireKey = (item: SubscriptionInsight) =>
      item.expire != null && item.expire > 0 ? item.expire : Number.MAX_SAFE_INTEGER;
    sorted.sort((a, b) => expireKey(a) - expireKey(b) || b.lastSeen - a.lastSeen);
  } else if (sortBy.value === "traffic") {
    sorted.sort((a, b) => {
      const ar = trafficRatio(a);
      const br = trafficRatio(b);
      if (ar < 0 && br < 0) return b.requests - a.requests || b.lastSeen - a.lastSeen;
      if (ar < 0) return 1;
      if (br < 0) return -1;
      return br - ar || b.requests - a.requests;
    });
  } else if (sortBy.value === "requests") {
    sorted.sort((a, b) => b.requests - a.requests || b.lastSeen - a.lastSeen);
  } else {
    sorted.sort((a, b) => b.lastSeen - a.lastSeen);
  }
  return sorted;
});

const page = ref(1);
const pageSize = useTablePageSize();
const pageCount = computed(() => Math.max(1, Math.ceil(filtered.value.length / Math.max(1, pageSize.value))));
const paged = computed(() => {
  const current = Math.min(Math.max(1, page.value), pageCount.value);
  const start = (current - 1) * pageSize.value;
  return filtered.value.slice(start, start + pageSize.value);
});

watch([query, statusFilter, sortBy, hoursValue], () => {
  page.value = 1;
});
watch(pageCount, (count) => {
  if (page.value > count) page.value = count;
});
function onPageSizeChange(next: number) {
  pageSize.value = next;
  page.value = 1;
}

const summary = computed(() => {
  const now = Date.now();
  let expiringSoon = 0;
  let expired = 0;
  let requests = 0;
  let withTraffic = 0;
  for (const item of items.value) {
    requests += item.requests;
    if (item.total != null && item.total > 0) withTraffic += 1;
    if (item.expire != null && item.expire > 0) {
      const ms = item.expire * 1000 - now;
      if (ms <= 0) expired += 1;
      else if (ms <= 7 * 86_400_000) expiringSoon += 1;
    }
  }
  return {
    total: items.value.length,
    expiringSoon,
    expired,
    requests,
    withTraffic,
    limited: items.value.length >= SUBSCRIPTION_LIMIT,
  };
});

function expiryMeta(expire: number | null): { label: string; className: string } {
  if (!expire || expire <= 0) return { label: t("未知"), className: "" };
  const diff = expire * 1000 - Date.now();
  if (diff <= 0) return { label: t("已过期"), className: "st-pill--danger" };
  if (diff < DAY_MS) return { label: t("不足 1 天"), className: "st-pill--warn" };
  if (diff <= 7 * DAY_MS) {
    return {
      label: t("{count} 天后到期", { count: Math.ceil(diff / DAY_MS) }),
      className: "st-pill--warn",
    };
  }
  return {
    label: new Date(expire * 1000).toLocaleDateString(localeTag()),
    className: "st-pill--ok",
  };
}

const hasActiveFilter = computed(() => Boolean(query.value.trim()) || statusFilter.value !== "all");
const emptyTitle = computed(() => (hasActiveFilter.value ? t("没有匹配的订阅") : t("暂无订阅数据")));
const emptyDesc = computed(() => {
  if (query.value.trim()) return t("换个订阅 ID、地址或域名关键词试试");
  if (statusFilter.value !== "all") return t("当前筛选没有结果，换个状态或调整时间范围试试");
  return t("只有后端确认是订阅配置的请求才会出现在这里");
});

function trafficInfo(item: SubscriptionInsight) {
  const has = item.total != null && item.total > 0;
  if (!has) return null;
  const used = (item.upload ?? 0) + (item.download ?? 0);
  const percent = Math.max(0, Math.min(100, Math.round((used / (item.total ?? 1)) * 100)));
  return { used, total: item.total ?? 0, percent };
}

function trafficTone(item: SubscriptionInsight): string {
  const percent = trafficInfo(item)?.percent ?? 0;
  return percent >= 90 ? "bg-danger" : percent >= 70 ? "bg-warn" : "bg-brand-text";
}

function firstUrl(item: SubscriptionInsight): string {
  return item.subUrls[0] ?? "";
}

function openUrlDialog(item: SubscriptionInsight) {
  urlDialogItem.value = item;
  urlDialogOpen.value = true;
}

function closeUrlDialog() {
  urlDialogOpen.value = false;
}

function onUrlDialogClosed() {
  if (!urlDialogOpen.value) urlDialogItem.value = null;
}

function selectDetailLog(log: RequestLogRecord) {
  detailLog.value = log;
  detailActiveId.value = log.id;
  void ensureIpGeo([log.clientIp]);
}

const recentLogColumnsAll = computed<DataTableColumn<RequestLogRecord>[]>(() => [
  {
    key: "time",
    label: t("时间"),
    width: 184,
    tdClass: "mono text-[11px] whitespace-nowrap text-ink-2",
    mobileMinWidth: 84,
    grow: 0.25,
  },
  {
    key: "result",
    label: t("结果"),
    width: 176,
    tdClass: "whitespace-nowrap",
    mobileWidth: 108,
    grow: 0.25,
  },
  {
    key: "nodes",
    label: t("节点"),
    align: "right",
    width: 76,
    maxWidth: 92,
    grow: 0.05,
    defaultHidden: true,
    tdClass: "mono",
  },
  {
    key: "traffic",
    label: t("流量"),
    align: "right",
    minWidth: 150,
    grow: 0.35,
    tdClass: "mono text-[11px] text-ink-2",
    mobileMinWidth: 112,
  },
  {
    key: "latency",
    label: t("耗时"),
    align: "right",
    width: 90,
    maxWidth: 120,
    grow: 0.15,
    tdClass: "mono",
  },
]);

const {
  visibleColumns: recentLogColumns,
  hiddenColumns: recentLogHiddenColumns,
  toggleColumn: toggleRecentLogColumn,
  resetColumns: resetRecentLogColumns,
  isDefaultColumns: recentLogColumnsDefault,
} = useTableColumns("subscription-recent-logs", recentLogColumnsAll);

function logTrafficSummary(log: RequestLogRecord, compact = false): string {
  const info = log.userinfo;
  if (!info || !info.total || info.total <= 0) return "—";
  const used = (info.upload ?? 0) + (info.download ?? 0);
  const usedText = formatBytes(used);
  const totalText = formatBytes(info.total);
  if (!compact) return usedText + " / " + totalText;
  const [usedValue, usedUnit] = usedText.split(" ");
  const [totalValue, totalUnit] = totalText.split(" ");
  return usedUnit === totalUnit ? `${usedValue}/${totalValue} ${totalUnit}` : `${usedText}/${totalText}`;
}

interface TrendChart {
  points: Array<{ ts: number; value: number; x: number; y: number }>;
  min: number;
  max: number;
  latest: number;
  polyline: string;
}

function buildTrend(points: Array<{ ts: number; value: number }>): TrendChart {
  if (points.length === 0) {
    return { points: [], min: 0, max: 0, latest: 0, polyline: "" };
  }
  const width = 320;
  const height = 56;
  const pad = 4;
  const min = Math.min(...points.map((point) => point.value));
  const max = Math.max(...points.map((point) => point.value));
  const span = max - min || 1;
  const coords = points.map((point, index) => {
    const x =
      points.length === 1 ? width / 2 : pad + (index / (points.length - 1)) * (width - pad * 2);
    const y = height - pad - ((point.value - min) / span) * (height - pad * 2);
    return {
      ...point,
      x: Math.round(x * 10) / 10,
      y: Math.round(y * 10) / 10,
    };
  });
  return {
    points: coords,
    min,
    max,
    latest: points[points.length - 1]!.value,
    polyline: coords.map((point) => point.x + "," + point.y).join(" "),
  };
}

const nodeTrend = computed(() => {
  const points = [...detailLogs.value]
    .reverse()
    .filter((log) => log.nodeCount != null)
    .map((log) => ({ ts: log.ts, value: log.nodeCount as number }));
  return buildTrend(points);
});

const trafficTrend = computed(() => {
  const points: Array<{ ts: number; value: number }> = [];
  for (const log of [...detailLogs.value].reverse()) {
    const info = log.userinfo;
    if (!info?.total || info.total <= 0) continue;
    const used = (info.upload ?? 0) + (info.download ?? 0);
    const percent = Math.max(0, Math.min(100, Math.round((used / info.total) * 100)));
    points.push({ ts: log.ts, value: percent });
  }
  return buildTrend(points);
});

function banPayloadFor(item: SubscriptionInsight): { type: BlacklistType; pattern: string } | null {
  if (item.subId) return { type: "sub_id", pattern: item.subId };
  if (item.subUrls[0]) return { type: "url", pattern: item.subUrls[0] };
  if (item.domains[0]) return { type: "domain", pattern: item.domains[0] };
  return null;
}

function banInsight(item: SubscriptionInsight, reason = t("来自订阅统计")) {
  const payload = banPayloadFor(item);
  if (!payload) return;
  emit("quickBan", { ...payload, reason });
}

function openDetail(item: SubscriptionInsight) {
  const seq = ++detailSeq;
  detailOpen.value = true;
  detailItem.value = item;
  detailLog.value = null;
  detailLogs.value = [];
  detailLogsError.value = "";
  detailError.value = "";
  detailActiveId.value = item.latestLogId || null;
  detailLoading.value = true;
  detailLogsLoading.value = true;
  if (!item.latestLogId) {
    detailLoading.value = false;
    detailLogsLoading.value = false;
    detailError.value = t("没有可用的请求日志");
    return;
  }
  api
    .logDetail(item.latestLogId)
    .then((log) => {
      if (seq !== detailSeq) return;
      selectDetailLog(log);
    })
    .catch((err) => {
      if (seq !== detailSeq) return;
      detailError.value = err instanceof Error ? err.message : t("未知错误");
    })
    .finally(() => {
      if (seq === detailSeq) detailLoading.value = false;
    });
  const logParams = item.subId
    ? { subId: item.subId, pageSize: 50 }
    : item.subUrls[0]
      ? { url: item.subUrls[0], pageSize: 50 }
      : item.domains[0]
        ? { domain: item.domains[0], pageSize: 50 }
        : { pageSize: 50 };
  api
    .logs(logParams)
    .then((res) => {
      if (seq !== detailSeq) return;
      detailLogs.value = res.items.filter((log) => log.responseKind === "subscription");
      void ensureIpGeo(detailLogs.value.slice(0, 20).map((log) => log.clientIp));
    })
    .catch((err) => {
      if (seq !== detailSeq) return;
      detailLogsError.value = err instanceof Error ? err.message : t("未知错误");
    })
    .finally(() => {
      if (seq === detailSeq) detailLogsLoading.value = false;
    });
}

function closeDetail() {
  detailOpen.value = false;
  detailSeq += 1;
}

function matchesSubscriptionFocus(item: SubscriptionInsight, key: string): boolean {
  const target = key.trim();
  if (!target) return false;
  return (
    item.key === target ||
    item.subId === target ||
    item.subUrls.includes(target) ||
    item.domains.includes(target) ||
    displayTitle(item) === target
  );
}

function focusSubscriptionByKey(key: string) {
  const target = key.trim();
  if (!target) return;
  if (query.value.trim() || statusFilter.value !== "all") {
    query.value = "";
    statusFilter.value = "all";
  }
  const found = items.value.find((item) => matchesSubscriptionFocus(item, target));
  if (!found) {
    emit("notify", t("未找到对应的订阅记录"), "err");
  } else {
    const index = filtered.value.findIndex((item) => item === found);
    if (index >= 0) page.value = Math.floor(index / Math.max(1, pageSize.value)) + 1;
    openDetail(found);
  }
  emit("consumeFocus");
}

function clearDetailData() {
  detailItem.value = null;
  detailLog.value = null;
  detailLogs.value = [];
  detailActiveId.value = null;
  detailError.value = "";
  detailLogsError.value = "";
  detailLoading.value = false;
  detailLogsLoading.value = false;
}

function onDetailClosed() {
  if (!detailOpen.value) clearDetailData();
}

function onDetailOpenChange(open: boolean) {
  if (open) {
    detailOpen.value = true;
  } else {
    closeDetail();
  }
}

function banFromDetail(payload: { type: BlacklistType; pattern: string; reason: string }) {
  emit("quickBan", payload);
}

function forwardNotify(msg: string, tone?: "ok" | "err") {
  emit("notify", msg, tone);
}

function banUrlFromDialog(url: string) {
  if (!urlDialogItem.value) return;
  emit("quickBan", {
    type: "url",
    pattern: url,
    reason: t("来自订阅统计 {id}", { id: displayTitle(urlDialogItem.value) }),
  });
}

async function copyText(text: string, key = "") {
  try {
    await copyToClipboard(text);
    if (key) markCopied(key);
    emit("notify", t("已复制到剪贴板"), "ok");
  } catch {
    emit("notify", t("复制失败，请手动复制"), "err");
  }
}

let loadSeq = 0;

async function load() {
  const seq = ++loadSeq;
  loading.value = true;
  try {
    const result = await api.subscriptions(hours.value, SUBSCRIPTION_LIMIT);
    if (seq === loadSeq) items.value = result;
  } catch (err) {
    if (seq === loadSeq) {
      emit(
        "notify",
        t("加载订阅统计失败：{reason}", {
          reason: err instanceof Error ? err.message : t("未知错误"),
        }),
        "err",
      );
    }
  } finally {
    if (seq === loadSeq) {
      loading.value = false;
      ready.value = true;
      if (props.focusSubscriptionId) focusSubscriptionByKey(props.focusSubscriptionId);
    }
  }
}

watch(
  () => props.focusSubscriptionId,
  (key) => {
    if (key && ready.value) focusSubscriptionByKey(key);
  },
);

watch(hours, () => {
  void load();
});

onMounted(() => {
  void load();
});
</script>

<template>
  <div class="st-page st-page--fill st-page--list">
    <UiPageLoading v-if="!ready" :label="t('正在加载订阅统计...')" />
    <template v-else>
    <section class="st-card st-stats-card" :aria-label="t('订阅概览指标')">
      <div class="st-stats-grid">
        <div class="st-stat-cell">
          <p class="st-stat-label">{{ t("订阅总数") }}</p>
          <p class="st-stat-value">{{ summary.total }}</p>
          <p class="st-stat-meta">
            {{
              summary.limited
                ? t("{range}内最近 {count} 个已确认订阅", {
                    range: hoursLabel,
                    count: SUBSCRIPTION_LIMIT,
                  })
                : t("{range}内已确认的订阅", { range: hoursLabel })
            }}
          </p>
        </div>
        <div class="st-stat-cell">
          <p class="st-stat-label">{{ t("到期提醒") }}</p>
          <p class="st-stat-value">
            {{ summary.expiringSoon }}
            <span class="st-stat-value__unit">/ {{ summary.expired }}</span>
          </p>
          <p class="st-stat-meta">{{ t("7 天内到期 / 已过期") }}</p>
        </div>
        <div class="st-stat-cell">
          <p class="st-stat-label">{{ t("累计请求") }}</p>
          <p class="st-stat-value">{{ summary.requests.toLocaleString() }}</p>
          <p class="st-stat-meta">{{ t("已确认的订阅请求次数") }}</p>
        </div>
        <div class="st-stat-cell">
          <p class="st-stat-label">
            <span class="sm:hidden">{{ t("有流量") }}</span>
            <span class="hidden sm:inline">{{ t("有流量数据") }}</span>
          </p>
          <p class="st-stat-value">{{ summary.withTraffic }}</p>
          <p class="st-stat-meta">{{ t("能读取到流量用量的订阅") }}</p>
        </div>
      </div>
    </section>

    <div class="st-card st-toolbar-card">
      <div class="st-subs-filters flex flex-wrap items-end gap-2">
        <label class="st-filter-field min-w-0 flex-1 sm:min-w-[200px]">
          <span class="st-filter-label">{{ t("搜索订阅") }}</span>
          <el-input v-model="query" :placeholder="t('订阅 ID / 地址 / 域名')" clearable>
            <template #prefix>
              <Search class="h-3.5 w-3.5" />
            </template>
          </el-input>
        </label>
        <div class="st-filter-field w-full sm:w-[136px] sm:shrink-0">
          <span class="st-filter-label">{{ t("状态") }}</span>
          <UiSelect v-model="statusFilter" :options="STATUS_OPTIONS" :aria-label="t('订阅状态筛选')" />
        </div>
        <div class="st-filter-field w-full sm:w-[164px] sm:shrink-0">
          <span class="st-filter-label">{{ t("排序") }}</span>
          <UiSelect v-model="sortBy" :options="SORT_OPTIONS" :aria-label="t('订阅排序')" />
        </div>
        <div class="st-filter-field w-full sm:w-[142px] sm:shrink-0">
          <span class="st-filter-label">{{ t("时间范围") }}</span>
          <UiSelect v-model="hoursValue" :options="HOURS_OPTIONS" :aria-label="t('时间范围')" />
        </div>
        <div class="st-subs-actions flex w-full items-center gap-2 sm:contents">
          <TableColumnFilter
            :columns="subscriptionColumnsAll"
            :hidden="subscriptionHiddenColumns"
            :is-default="subscriptionColumnsDefault"
            @toggle="toggleSubscriptionColumn"
            @reset="resetSubscriptionColumns"
          />
          <UiButton
            :disabled="loading"
            @click="load"
            variant="quiet"
            size="sm"
            class="min-w-0 flex-1 sm:flex-none sm:shrink-0"
          >
            <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': loading }" />
            {{ t("刷新") }}
          </UiButton>
        </div>
      </div>
    </div>

    <div class="st-card st-table-card overflow-hidden">
      <DataTable
        :columns="subscriptionColumns"
        :rows="paged"
        :row-key="(row) => row.key"
        :label="t('订阅统计')"
        :loading="loading && items.length === 0"
        :skeleton-rows="5"
        :empty="!loading && filtered.length === 0"
        fill
        clickable-rows
        @row-click="openDetail"
      >
        <template #cell-sub="{ row: item }">
          <div class="min-w-0">
            <span class="st-table-primary mono block truncate" :title="displayTitle(item)">
              {{ displayTitle(item) }}
            </span>
            <div
              v-if="item.domains.length > 0"
              class="st-table-secondary mono truncate"
              :title="item.domains.join(' · ')"
            >
              {{ item.domains.slice(0, 2).join(" · ") }}
            </div>
          </div>
        </template>
        <template #cell-url="{ row: item }">
          <div v-if="item.subUrls.length > 0" class="min-w-0">
            <span
              class="mono block truncate text-[11.5px] leading-relaxed text-ink"
              :title="item.subUrls.join('\n')"
            >
              {{ firstUrl(item) }}
            </span>
            <button
              v-if="item.subUrls.length > 1"
              type="button"
              class="st-table-link mt-0.5"
              :title="t('查看全部 {count} 个订阅地址', { count: item.subUrls.length })"
              @click.stop="openUrlDialog(item)"
            >
              {{ t("查看全部 {count} 个地址", { count: item.subUrls.length }) }}
              <ChevronRight class="h-3 w-3" aria-hidden="true" />
            </button>
          </div>
          <span v-else class="text-ink-3">—</span>
        </template>
        <template #head-nodes>
          <span :title="t('只统计能识别的订阅格式；旧日志或未知格式会显示 —')">{{ t("节点") }}</span>
        </template>
        <template #cell-requests="{ row: item }">{{ item.requests }}</template>
        <template #cell-nodes="{ row: item }">
          <span v-if="item.nodeCount != null" :title="t('最近一次可识别的订阅响应节点数量')">{{ item.nodeCount }}</span>
          <span v-else class="text-ink-3">—</span>
        </template>
        <template #cell-traffic="{ row: item }">
          <template v-if="trafficInfo(item)">
            <div class="st-sub-traffic-text mono text-[11px] whitespace-nowrap text-ink-3">
              <span>{{ formatBytes(trafficInfo(item)!.used) }}</span>
              <span class="st-sub-traffic-sep"> / </span>
              <span class="st-sub-traffic-total">{{ formatBytes(trafficInfo(item)!.total) }}</span>
            </div>
            <div class="mt-1.5 flex items-center gap-1.5">
              <div class="h-1.5 min-w-0 flex-1 overflow-hidden rounded-full bg-sink">
                <div
                  class="h-full rounded-full transition-[width]"
                  :class="trafficTone(item)"
                  :style="{ width: trafficInfo(item)!.percent + '%' }"
                />
              </div>
              <span class="mono shrink-0 text-[11px] text-ink-3">{{ trafficInfo(item)!.percent }}%</span>
            </div>
          </template>
          <span v-else class="text-ink-3">—</span>
        </template>
        <template #cell-expire="{ row: item }">
          <el-tag
            class="st-pill"
            :class="expiryMeta(item.expire).className"
            :title="expiryMeta(item.expire).label"
          >
            {{ expiryMeta(item.expire).label }}
          </el-tag>
        </template>
        <template #cell-lastSeen="{ row: item }">
          <span class="mono whitespace-nowrap" :title="formatTime(item.lastSeen)">{{ formatShortTime(item.lastSeen) }}</span>
        </template>
        <template #cell-actions="{ row: item }">
          <div class="st-table-cell-actions">
            <UiButton
              variant="ghost"
              size="sm"
              :title="t('查看订阅详情')"
              :aria-label="t('查看订阅详情')"
              @click.stop="openDetail(item)"
            >
              <Eye class="h-3.5 w-3.5" />
              {{ t("详情") }}
            </UiButton>
            <UiButton
              v-if="banPayloadFor(item)"
              variant="danger-quiet"
              size="sm"
              :title="t('将该订阅加入黑名单')"
              :aria-label="t('将该订阅加入黑名单')"
              @click.stop="banInsight(item)"
            >
              <ShieldBan class="h-3.5 w-3.5" />
              {{ t("拉黑") }}
            </UiButton>
          </div>
        </template>
        <template #mobile="{ row: item }">
          <MobileCard clickable :aria-label="t('查看订阅详情')" @click="openDetail(item)">
            <template #title>
              <span class="st-mcard-primary break-all">{{ displayTitle(item) }}</span>
              <el-tag class="st-pill shrink-0" :class="expiryMeta(item.expire).className">
                {{ expiryMeta(item.expire).label }}
              </el-tag>
            </template>
            <template #aside>
              <ChevronRight class="h-4 w-4 shrink-0" aria-hidden="true" />
            </template>
            <template #subtitle>
              <span class="block truncate" :title="item.domains.join(' · ') || firstUrl(item)">
                {{ item.domains.join(" · ") || firstUrl(item) || "—" }}
              </span>
            </template>
            <div v-if="trafficInfo(item)" class="st-mcard-progress">
              <div class="st-mcard-progress__head">
                <span class="mono text-ink-2">
                  {{ formatBytes(trafficInfo(item)!.used) }} / {{ formatBytes(trafficInfo(item)!.total) }}
                </span>
                <span class="mono">{{ trafficInfo(item)!.percent }}%</span>
              </div>
              <div class="st-mcard-progress__track">
                <span
                  class="st-mcard-progress__bar"
                  :class="trafficTone(item)"
                  :style="{ width: trafficInfo(item)!.percent + '%' }"
                />
              </div>
            </div>
            <span v-else class="text-[12px] text-ink-3">{{ t("无流量数据") }}</span>
            <div class="st-mcard-facts">
              <span class="st-mcard-facts__item">{{ t("请求") }} <span class="mono">{{ item.requests.toLocaleString() }}</span></span>
              <span class="st-mcard-facts__item">{{ t("节点") }} <span class="mono">{{ item.nodeCount ?? "—" }}</span></span>
              <span class="st-mcard-facts__item">{{ t("最近") }} <span class="mono">{{ formatShortTime(item.lastSeen) }}</span></span>
            </div>
            <template #footer>
              <div class="st-mcard-actions st-mcard-actions--end">
                <UiButton
                  v-if="banPayloadFor(item)"
                  variant="danger-quiet"
                  size="sm"
                  @click.stop="banInsight(item)"
                >
                  <ShieldBan class="h-3.5 w-3.5" />
                  {{ t("加入黑名单") }}
                </UiButton>
              </div>
            </template>
          </MobileCard>
        </template>
        <template #empty>
          <EmptyState :icon="Gauge" :title="emptyTitle" :description="emptyDesc" />
        </template>
      </DataTable>
      <UiPagination
        :total="filtered.length"
        :page="page"
        :page-size="pageSize"
        :unit="t('个订阅')"
        :disabled="loading"
        @update:page="page = $event"
        @update:page-size="onPageSizeChange"
      />
    </div>

    <UiDialog
      :open="urlDialogOpen"
      :title="t('订阅地址')"
      :description="urlDialogItem ? t('订阅：{id} · 共 {count} 个地址', { id: displayTitle(urlDialogItem), count: urlDialogItem.subUrls.length }) : undefined"
      size="xl"
      @update:open="(open) => (open ? (urlDialogOpen = true) : closeUrlDialog())"
      @closed="onUrlDialogClosed"
    >
      <div v-if="urlDialogItem" class="space-y-2.5">
        <div
          v-for="u in urlDialogItem.subUrls"
          :key="u"
          class="rounded-field border border-line bg-soft p-3"
        >
          <div class="mono break-all text-[11px] leading-relaxed text-ink">{{ u }}</div>
          <div class="mt-2 flex flex-wrap items-center gap-1">
            <UiButton
              @click="copyText(u, `url:${u}`)"
              variant="ghost"
              size="sm"
              class="h-7 px-2 text-[0.72rem]"
              :class="{ 'is-copied': isCopied(`url:${u}`) }"
            >
              <Check v-if="isCopied(`url:${u}`)" class="h-3 w-3" />
              <Copy v-else class="h-3 w-3" />
              {{ isCopied(`url:${u}`) ? t("已复制") : t("复制地址") }}
            </UiButton>
            <UiButton
              @click="banUrlFromDialog(u)"
              variant="ghost"
              size="sm"
              class="h-7 px-2 text-[0.72rem] hover:text-danger"
            >
              <ShieldBan class="h-3 w-3" /> {{ t("加入黑名单") }}
            </UiButton>
          </div>
        </div>
      </div>
    </UiDialog>

    <UiDialog
      :open="detailOpen"
      :title="t('订阅详情')"
      :description="detailItem ? t('订阅：{id} · 最近请求 {time}', { id: displayTitle(detailItem), time: formatFullTime(detailItem.lastSeen) }) : undefined"
      size="xl"
      @update:open="onDetailOpenChange"
      @closed="onDetailClosed"
    >
      <div v-if="detailItem" class="space-y-6 text-xs">
        <div class="flex flex-wrap items-center gap-2">
          <el-tag class="st-pill st-pill--dot st-pill--ok">{{ t("订阅响应") }}</el-tag>
          <el-tag class="st-pill">
            {{ t("请求") }} <span class="mono text-ink">{{ detailItem.requests.toLocaleString() }}</span> {{ t("次") }}
          </el-tag>
          <el-tag
            v-if="detailItem.nodeCount != null"
            class="st-pill"
            :title="t('最近一次可识别的订阅响应节点数量；旧日志或未知格式为空')"
          >
            {{ t("节点数") }} <span class="mono text-ink">{{ detailItem.nodeCount }}</span>
          </el-tag>
          <el-tag v-if="trafficInfo(detailItem)" class="st-pill">
            {{ t("流量") }}
            <span class="mono text-ink">
              {{ formatBytes(trafficInfo(detailItem)!.used) }} / {{ formatBytes(trafficInfo(detailItem)!.total) }}
            </span>
          </el-tag>
          <el-tag class="st-pill" :class="expiryMeta(detailItem.expire).className">
            {{ t("到期 {label}", { label: expiryMeta(detailItem.expire).label }) }}
          </el-tag>
          <el-tag class="st-pill">
            {{ t("首次") }} <span class="mono text-ink">{{ formatTime(detailItem.firstSeen) }}</span>
          </el-tag>
          <el-tag class="st-pill">
            {{ t("最近出现") }} <span class="mono text-ink">{{ formatTime(detailItem.lastSeen) }}</span>
          </el-tag>
        </div>

        <div class="grid grid-cols-1 gap-3 md:grid-cols-2">
          <div class="rounded-card border border-line bg-soft p-3">
            <div class="flex flex-wrap items-center justify-between gap-2">
              <span class="text-[11px] text-ink-3">{{ t("节点数趋势") }}</span>
              <span v-if="nodeTrend.points.length" class="mono text-[11px] text-ink-2">
                {{ t("最新 {latest} · 最低 {min} / 最高 {max}", { latest: nodeTrend.latest, min: nodeTrend.min, max: nodeTrend.max }) }}
              </span>
              <span v-else class="text-[11px] text-ink-3">{{ t("暂无数据") }}</span>
            </div>
            <svg
              v-if="nodeTrend.points.length"
              viewBox="0 0 320 56"
              preserveAspectRatio="none"
              class="mt-2 h-14 w-full text-brand-text"
              role="img"
              :aria-label="t('节点数趋势')"
            >
              <line x1="4" y1="52" x2="316" y2="52" stroke="currentColor" stroke-opacity="0.15" />
              <polyline
                v-if="nodeTrend.points.length > 1"
                :points="nodeTrend.polyline"
                fill="none"
                stroke="currentColor"
                stroke-width="2"
                vector-effect="non-scaling-stroke"
                stroke-linecap="round"
                stroke-linejoin="round"
              />
              <circle
                v-for="point in nodeTrend.points"
                :key="point.ts"
                :cx="point.x"
                :cy="point.y"
                r="2.4"
                fill="currentColor"
              />
            </svg>
            <p v-else class="mt-2 text-[11px] text-ink-3">{{ t("旧日志或无法识别的格式不记录节点数") }}</p>
          </div>
          <div class="rounded-card border border-line bg-soft p-3">
            <div class="flex flex-wrap items-center justify-between gap-2">
              <span class="text-[11px] text-ink-3">{{ t("流量使用趋势") }}</span>
              <span v-if="trafficTrend.points.length" class="mono text-[11px] text-ink-2">
                {{ t("最新 {latest}% · 最低 {min}% / 最高 {max}%", { latest: trafficTrend.latest, min: trafficTrend.min, max: trafficTrend.max }) }}
              </span>
              <span v-else class="text-[11px] text-ink-3">{{ t("暂无数据") }}</span>
            </div>
            <svg
              v-if="trafficTrend.points.length"
              viewBox="0 0 320 56"
              preserveAspectRatio="none"
              class="mt-2 h-14 w-full text-brand-text"
              role="img"
              :aria-label="t('流量使用趋势')"
            >
              <line x1="4" y1="52" x2="316" y2="52" stroke="currentColor" stroke-opacity="0.15" />
              <polyline
                v-if="trafficTrend.points.length > 1"
                :points="trafficTrend.polyline"
                fill="none"
                stroke="currentColor"
                stroke-width="2"
                vector-effect="non-scaling-stroke"
                stroke-linecap="round"
                stroke-linejoin="round"
              />
              <circle
                v-for="point in trafficTrend.points"
                :key="point.ts"
                :cx="point.x"
                :cy="point.y"
                r="2.4"
                fill="currentColor"
              />
            </svg>
            <p v-else class="mt-2 text-[11px] text-ink-3">{{ t("上游返回 Subscription-UserInfo 后才记录流量") }}</p>
          </div>
        </div>

        <section class="space-y-2.5">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <p class="st-rule-title">{{ t("订阅地址（{count}）", { count: detailItem.subUrls.length }) }}</p>
            <span class="text-[11px] text-ink-3">{{ t("用于区分不同订阅") }}</span>
          </div>
          <div v-if="detailItem.subUrls.length > 0" class="space-y-2">
            <div
              v-for="u in detailItem.subUrls"
              :key="u"
              class="rounded-field border border-line bg-soft px-3 py-2"
            >
              <div class="mono break-all text-[11px] leading-relaxed text-ink">{{ u }}</div>
              <div class="mt-1.5 flex flex-wrap items-center gap-1">
                <UiButton
                  @click="copyText(u, `detail-url:${u}`)"
                  variant="ghost"
                  size="sm"
                  class="h-7 px-2 text-[0.72rem]"
                >
                  <Check v-if="isCopied(`detail-url:${u}`)" class="h-3 w-3" />
                  <Copy v-else class="h-3 w-3" />
                  {{ isCopied(`detail-url:${u}`) ? t("已复制") : t("复制地址") }}
                </UiButton>
                <UiButton
                  @click="banFromDetail({ type: 'url', pattern: u, reason: t('来自订阅统计') })"
                  variant="ghost"
                  size="sm"
                  class="h-7 px-2 text-[0.72rem] hover:text-danger"
                >
                  <ShieldBan class="h-3 w-3" /> {{ t("加入黑名单") }}
                </UiButton>
              </div>
            </div>
          </div>
          <p v-else class="text-ink-3">{{ t("未记录订阅地址") }}</p>
        </section>

        <section class="space-y-2.5">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <p class="st-rule-title">{{ t("最近请求（{count}）", { count: detailLogs.length }) }}</p>
            <div class="flex flex-wrap items-center justify-end gap-2">
              <span class="text-[11px] text-ink-3">{{ t("点击切换下方详情，最多显示最近 50 条") }}</span>
              <TableColumnFilter
                :columns="recentLogColumnsAll"
                :hidden="recentLogHiddenColumns"
                :is-default="recentLogColumnsDefault"
                @toggle="toggleRecentLogColumn"
                @reset="resetRecentLogColumns"
              />
            </div>
          </div>
          <p v-if="detailLogsLoading && detailLogs.length === 0" class="text-ink-3">{{ t("正在加载最近请求...") }}</p>
          <p v-else-if="detailLogsError" class="text-danger">{{ t("加载最近请求失败：{error}", { error: detailLogsError }) }}</p>
          <p v-else-if="detailLogs.length === 0" class="text-ink-3">{{ t("暂无更多历史请求") }}</p>
          <DataTable
            v-else
            class="st-table-frame rounded-card border border-line"
            :columns="recentLogColumns"
            :rows="detailLogs"
            :row-key="(row) => row.id"
            :label="t('最近请求')"
            clickable-rows
            :row-class="(row) => (detailActiveId === row.id ? 'bg-soft' : '')"
            @row-click="selectDetailLog"
          >
            <template #cell-time="{ row }">
              <span class="whitespace-nowrap sm:hidden">{{ formatClock(row.ts) }}</span>
              <span class="hidden whitespace-nowrap sm:inline">{{ formatFullTime(row.ts) }}</span>
            </template>
            <template #cell-result="{ row }">
              <el-tag class="st-pill st-pill--dot" :class="ACTION_META[row.action].className">
                {{ ACTION_META[row.action].label }}
                <span class="mono font-normal opacity-70">{{ row.statusCode }}</span>
              </el-tag>
            </template>
            <template #cell-nodes="{ row }">{{ row.nodeCount != null ? row.nodeCount : "—" }}</template>
            <template #cell-traffic="{ row }">
              <span class="hidden sm:inline">{{ logTrafficSummary(row) }}</span>
              <span class="sm:hidden">{{ logTrafficSummary(row, true) }}</span>
            </template>
            <template #cell-latency="{ row }">{{ formatLatencyMs(row.latencyMs) }}</template>
            <template #mobile="{ row }">
              <MobileCard
                compact
                clickable
                :active="detailActiveId === row.id"
                :aria-label="t('查看请求日志 {id}', { id: row.id })"
                @click="selectDetailLog(row)"
              >
                <template #title>
                  <span class="mono text-[12px] font-medium text-ink-3">{{ formatTime(row.ts) }}</span>
                  <el-tag class="st-pill st-pill--dot" :class="ACTION_META[row.action].className">
                    {{ ACTION_META[row.action].label }}
                    <span class="mono font-normal opacity-70">{{ row.statusCode }}</span>
                  </el-tag>
                </template>
                <template #aside>
                  <span v-if="detailActiveId === row.id" class="text-[11px] font-medium text-brand-text">{{ t("查看中") }}</span>
                  <ChevronRight class="h-4 w-4 shrink-0" aria-hidden="true" />
                </template>
                <div class="st-mcard-facts">
                  <span class="st-mcard-facts__item">{{ t("节点") }} <span class="mono">{{ row.nodeCount != null ? row.nodeCount : "—" }}</span></span>
                  <span class="st-mcard-facts__item">{{ t("流量") }} <span class="mono">{{ logTrafficSummary(row, true) }}</span></span>
                  <span class="st-mcard-facts__item">{{ t("耗时") }} <span class="mono">{{ formatLatencyMs(row.latencyMs) }}</span></span>
                </div>
              </MobileCard>
            </template>
          </DataTable>
        </section>

        <section class="space-y-2.5">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <p class="st-rule-title">{{ t("请求详情") }}</p>
            <span v-if="detailLog" class="mono text-[11px] text-ink-3">
              {{ t("日志 #{id} · {time}", { id: detailLog.id, time: formatFullTime(detailLog.ts) }) }}
            </span>
          </div>
          <p v-if="detailLoading" class="text-ink-3">{{ t("正在加载请求详情...") }}</p>
          <div
            v-else-if="detailError"
            class="rounded-field border border-line bg-soft px-3 py-2 text-danger"
          >
            {{ t("加载请求详情失败：{error}", { error: detailError }) }}
          </div>
          <RequestLogDetail
            v-else-if="detailLog"
            :log="detailLog"
            @quick-ban="banFromDetail"
            @notify="forwardNotify"
          />
        </section>
      </div>
      <template #footer>
        <UiButton
          v-if="detailItem && banPayloadFor(detailItem)"
          variant="danger-quiet"
          size="sm"
          :title="t('将该订阅加入黑名单')"
          @click="banInsight(detailItem)"
        >
          <ShieldBan class="h-3.5 w-3.5" />
          {{ t("加入黑名单") }}
        </UiButton>
        <span
          v-if="detailItem && banPayloadFor(detailItem)"
          class="st-dialog-foot-divider"
          aria-hidden="true"
        ></span>
        <UiButton variant="quiet" size="sm" @click="closeDetail">{{ t("关闭") }}</UiButton>
      </template>
    </UiDialog>
    </template>
  </div>
</template>
