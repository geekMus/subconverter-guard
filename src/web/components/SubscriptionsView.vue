<script setup lang="ts">
import { localeTag, t } from "@shared/i18n";
import type { BlacklistType, SubscriptionInsight } from "@shared/types";
import { Check, ChevronRight, Copy, Eye, Gauge, Lock, RefreshCw, Search, ShieldBan } from "lucide-vue-next";
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { api } from "../api";
import { copyToClipboard } from "../clipboard";
import { useCopyFeedback } from "../composables/useCopyFeedback";
import {
  isMaskedUrl,
  STAR_STATUS_EVENT,
  URL_MASK_EVENT,
  useStarStatus,
} from "../composables/useStarStatus";
import { formatBytes, formatShortTime, formatTime, formatTimeWindow } from "../format";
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

const emit = defineEmits<{
  openDetail: [item: SubscriptionInsight];
  quickBan: [payload: { type: BlacklistType; pattern: string; reason: string }];
  notify: [msg: string, tone?: "ok" | "err"];
}>();

const { isCopied, markCopied } = useCopyFeedback();
const { subscriptionUrlsMasked, isStarVerified, unlockSubscriptionUrls } = useStarStatus();

function handleMaskRefresh() {
  void load();
}

function unlockFromSubscriptions() {
  void unlockSubscriptionUrls((msg, tone) => emit("notify", msg, tone));
}

const items = ref<SubscriptionInsight[]>([]);
const urlDialogItem = ref<SubscriptionInsight | null>(null);
const urlDialogOpen = ref(false);

function displayTitle(item: SubscriptionInsight): string {
  if (item.subId && isMaskedUrl(item.subId) && item.domains[0]) {
    return `${item.domains[0]} · ${item.subId}`;
  }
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
    label: t("订阅链接"),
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

function banPayloadFor(item: SubscriptionInsight): { type: BlacklistType; pattern: string } | null {
  if (item.subId && !isMaskedUrl(item.subId)) return { type: "sub_id", pattern: item.subId };
  if (item.subUrls[0] && !isMaskedUrl(item.subUrls[0])) return { type: "url", pattern: item.subUrls[0] };
  if (item.domains[0]) return { type: "domain", pattern: item.domains[0] };
  return null;
}

function banInsight(
  item: SubscriptionInsight,
  reason = t("来自订阅统计 {id}", { id: displayTitle(item) }),
) {
  const payload = banPayloadFor(item);
  if (!payload) return;
  emit("quickBan", { ...payload, reason });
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
    if (seq === loadSeq) {
      items.value = result;
      if (urlDialogOpen.value && urlDialogItem.value) {
        const prev = urlDialogItem.value;
        const refreshed =
          result.find((entry) => prev.latestLogId > 0 && entry.latestLogId === prev.latestLogId) ??
          result.find((entry) => entry.key === prev.key) ??
          result.find(
            (entry) =>
              entry.domains[0] &&
              entry.domains[0] === prev.domains[0] &&
              entry.requests === prev.requests &&
              entry.subUrls.length === prev.subUrls.length,
          );
        if (refreshed) urlDialogItem.value = refreshed;
      }
    }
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
    }
  }
}

watch(hours, () => {
  void load();
});

onMounted(() => {
  window.addEventListener(STAR_STATUS_EVENT, handleMaskRefresh);
  window.addEventListener(URL_MASK_EVENT, handleMaskRefresh);
  void load();
});

onBeforeUnmount(() => {
  window.removeEventListener(STAR_STATUS_EVENT, handleMaskRefresh);
  window.removeEventListener(URL_MASK_EVENT, handleMaskRefresh);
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

    <div v-if="subscriptionUrlsMasked" class="st-card st-mask-banner">
      <div class="st-mask-banner__main">
        <Lock class="h-3.5 w-3.5 shrink-0 text-warn" />
        <span>
          {{
            isStarVerified
              ? t("当前已开启订阅地址脱敏（仅保留域名），可在「系统 → 安全与维护」关闭。")
              : t("订阅地址默认已打码（仅保留域名），完成 GitHub Star 验证后可关闭脱敏查看完整地址。")
          }}
        </span>
      </div>
      <UiButton variant="primary" size="sm" class="st-mask-banner__btn" @click="unlockFromSubscriptions">
        {{ t("解锁") }}
      </UiButton>
    </div>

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
        @row-click="emit('openDetail', $event)"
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
              :title="t('查看全部 {count} 个订阅链接', { count: item.subUrls.length })"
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
              @click.stop="emit('openDetail', item)"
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
          <MobileCard clickable :aria-label="t('查看订阅详情')" @click="emit('openDetail', item)">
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
      :title="t('订阅链接')"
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
              v-if="!isMaskedUrl(u)"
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
              v-if="!isMaskedUrl(u)"
              @click="banUrlFromDialog(u)"
              variant="ghost"
              size="sm"
              class="h-7 px-2 text-[0.72rem] hover:text-danger"
            >
              <ShieldBan class="h-3 w-3" /> {{ t("加入黑名单") }}
            </UiButton>
            <UiButton
              v-else
              @click="unlockFromSubscriptions"
              variant="ghost"
              size="sm"
              class="h-7 px-2 text-[0.72rem]"
            >
              <Lock class="h-3 w-3" /> {{ t("解锁") }}
            </UiButton>
          </div>
        </div>
      </div>
    </UiDialog>

    </template>
  </div>
</template>

<style scoped>
.st-mask-banner {
  flex: none;
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px 14px;
  padding: 10px 14px;
}

.st-mask-banner__main {
  display: flex;
  align-items: flex-start;
  gap: 8px;
  min-width: 0;
  flex: 1 1 auto;
  font-size: 12px;
  line-height: 1.5;
  color: var(--st-ink-2);
}

.st-mask-banner__main svg {
  margin-top: 2px;
}

.st-mask-banner__btn {
  flex: none;
}

@media (max-width: 639px) {
  .st-mask-banner {
    flex-direction: column;
    align-items: stretch;
    gap: 8px;
    padding: 10px 12px;
  }

  .st-mask-banner__btn {
    width: 100%;
    min-height: 36px;
    justify-content: center;
  }
}
</style>
