<script setup lang="ts">
import { localeTag, t } from "@shared/i18n";
import type {
  BlacklistType,
  RequestLogRecord,
  SubscriptionInsight,
} from "@shared/types";
import { Check, ChevronRight, Copy, Download, Eye, Gauge, RefreshCw, Search, ShieldBan } from "lucide-vue-next";
import { computed, onMounted, ref, watch } from "vue";
import { api } from "../api";
import { copyToClipboard } from "../clipboard";
import { useCopyFeedback } from "../composables/useCopyFeedback";
import { ACTION_META, formatFullTime, formatLatencyMs, formatShortTime, formatTime, formatTimeWindow } from "../format";
import { ensureIpGeo } from "../ipGeo";
import RequestLogDetail from "./RequestLogDetail.vue";
import DataTable from "./ui/DataTable.vue";
import EmptyState from "./ui/EmptyState.vue";
import MobileCard from "./ui/MobileCard.vue";
import type { DataTableColumn } from "./ui/dataTable";
import { useTablePageSize } from "../tablePageSize";
import UiDialog from "./ui/UiDialog.vue";
import UiPageLoading from "./ui/UiPageLoading.vue";
import UiPagination from "./ui/UiPagination.vue";
import UiSelect from "./ui/UiSelect.vue";
import UiButton from "./ui/UiButton.vue";

const emit = defineEmits<{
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

const subscriptionColumns = computed<DataTableColumn<SubscriptionInsight>[]>(() => [
  {
    key: "sub",
    label: t("订阅 / 域名"),
    tdClass: "min-w-0 align-middle",
    minWidth: 190,
    mobileMinWidth: 144,
    tabletMinWidth: 176,
    maxWidth: 310,
    grow: 1.0,
  },
  {
    key: "url",
    label: t("订阅地址"),
    minWidth: 230,
    maxWidth: 640,
    grow: 2.2,
    thClass: "hidden min-[1440px]:table-cell",
    tdClass: "hidden min-w-0 align-middle min-[1440px]:table-cell",
  },
  {
    key: "requests",
    label: t("请求"),
    thClass: "hidden md:table-cell",
    tdClass: "mono hidden whitespace-nowrap text-ink md:table-cell",
    width: 88,
    tabletWidth: 88,
    maxWidth: 108,
    grow: 0.12,
  },
  {
    key: "lastSeen",
    label: t("最近出现"),
    thClass: "hidden lg:table-cell",
    tdClass: "mono hidden whitespace-nowrap text-[11.5px] text-ink-3 lg:table-cell",
    width: 142,
    maxWidth: 190,
    grow: 0.35,
  },
  {
    key: "actions",
    label: t("操作"),
    align: "right",
    fixed: "right",
    thClass: "hidden sm:table-cell",
    tdClass: "hidden whitespace-nowrap sm:table-cell",
    width: 172,
    tabletWidth: 172,
    maxWidth: 190,
    grow: 0.06,
  },
]);

let detailSeq = 0;
const loading = ref(true);
const ready = ref(false);
const query = ref("");
const sortBy = ref("recent");
const SORT_OPTIONS = computed(() => [
  { value: "recent", label: t("最近出现") },
  { value: "requests", label: t("请求次数最多") },
]);
const SUBSCRIPTION_LIMIT = 500;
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

const filtered = computed(() => {
  const q = query.value.trim().toLowerCase();
  const result = items.value.filter((item) => {
    if (!q) return true;
    return (
      item.subId.toLowerCase().includes(q) ||
      item.domains.some((d) => d.toLowerCase().includes(q)) ||
      item.subUrls.some((u) => u.toLowerCase().includes(q))
    );
  });
  const sorted = [...result];
  if (sortBy.value === "requests") {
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

watch([query, sortBy, hoursValue], () => {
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
  const domains = new Set<string>();
  let requests = 0;
  let withAddress = 0;
  for (const item of items.value) {
    requests += item.requests;
    if (item.subUrls.length > 0) withAddress += 1;
    for (const domain of item.domains) {
      if (domain) domains.add(domain.toLowerCase());
    }
  }
  return {
    total: items.value.length,
    requests,
    withAddress,
    domains: domains.size,
    limited: items.value.length >= SUBSCRIPTION_LIMIT,
  };
});

const hasActiveFilter = computed(() => Boolean(query.value.trim()));
const emptyTitle = computed(() => (hasActiveFilter.value ? t("没有匹配的订阅") : t("暂无订阅数据")));
const emptyDesc = computed(() => {
  if (query.value.trim()) return t("换个订阅 ID、地址或域名关键词试试");
  return t("只有后端确认是订阅配置的请求才会出现在这里");
});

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

const recentLogColumns = computed<DataTableColumn<RequestLogRecord>[]>(() => [
  {
    key: "time",
    label: t("时间"),
    width: 160,
    tdClass: "mono text-[11px] whitespace-nowrap text-ink-2",
    mobileMinWidth: 84,
  },
  {
    key: "result",
    label: t("结果"),
    width: 168,
    tdClass: "whitespace-nowrap",
    mobileWidth: 108,
  },
  {
    key: "latency",
    label: t("耗时"),
    align: "right",
    width: 84,
    thClass: "hidden md:table-cell",
    tdClass: "mono hidden md:table-cell",
  },
]);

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

function exportSubscriptions(format: "csv" | "json") {
  window.location.assign(
    api.subscriptionsExportUrl({ hours: hours.value, limit: SUBSCRIPTION_LIMIT, format }),
  );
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
    }
  }
}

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
          <p class="st-stat-label">{{ t("累计请求") }}</p>
          <p class="st-stat-value">{{ summary.requests.toLocaleString() }}</p>
          <p class="st-stat-meta">{{ t("已确认的订阅请求次数") }}</p>
        </div>
        <div class="st-stat-cell">
          <p class="st-stat-label">{{ t("有订阅地址") }}</p>
          <p class="st-stat-value">{{ summary.withAddress }}</p>
          <p class="st-stat-meta">{{ t("记录了订阅地址的订阅") }}</p>
        </div>
        <div class="st-stat-cell">
          <p class="st-stat-label">{{ t("关联域名") }}</p>
          <p class="st-stat-value">{{ summary.domains }}</p>
          <p class="st-stat-meta">{{ t("不同订阅来源域名") }}</p>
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
        <div class="st-filter-field w-full sm:w-[164px] sm:shrink-0">
          <span class="st-filter-label">{{ t("排序") }}</span>
          <UiSelect v-model="sortBy" :options="SORT_OPTIONS" :aria-label="t('订阅排序')" />
        </div>
        <div class="st-filter-field w-full sm:w-[142px] sm:shrink-0">
          <span class="st-filter-label">{{ t("时间范围") }}</span>
          <UiSelect v-model="hoursValue" :options="HOURS_OPTIONS" :aria-label="t('时间范围')" />
        </div>
        <div class="st-subs-actions flex w-full items-center gap-2 sm:contents">
          <UiButton
            @click="exportSubscriptions('csv')"
            variant="quiet"
            size="sm"
            class="min-w-0 flex-1 px-2.5 sm:flex-none sm:shrink-0"
            :title="t('导出当前时间范围内的订阅汇总 CSV')"
          >
            <Download class="h-3.5 w-3.5" />
            CSV
          </UiButton>
          <UiButton
            @click="exportSubscriptions('json')"
            variant="quiet"
            size="sm"
            class="min-w-0 flex-1 px-2.5 sm:flex-none sm:shrink-0"
            :title="t('导出当前时间范围内的订阅汇总 JSON')"
          >
            <Download class="h-3.5 w-3.5" />
            JSON
          </UiButton>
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
        column-resize-key="subscriptions"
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
        <template #cell-requests="{ row: item }">{{ item.requests }}</template>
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
            </template>
            <template #aside>
              <ChevronRight class="h-4 w-4 shrink-0" aria-hidden="true" />
            </template>
            <template #subtitle>
              <span class="block truncate" :title="item.domains.join(' · ') || firstUrl(item)">
                {{ item.domains.join(" · ") || firstUrl(item) || "—" }}
              </span>
            </template>
            <div class="st-mcard-facts">
              <span class="st-mcard-facts__item">{{ t("请求") }} <span class="mono">{{ item.requests.toLocaleString() }}</span></span>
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
          <el-tag class="st-pill">
            {{ t("首次") }} <span class="mono text-ink">{{ formatTime(detailItem.firstSeen) }}</span>
          </el-tag>
          <el-tag class="st-pill">
            {{ t("最近出现") }} <span class="mono text-ink">{{ formatTime(detailItem.lastSeen) }}</span>
          </el-tag>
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
            <span class="text-[11px] text-ink-3">{{ t("点击切换下方详情，最多显示最近 50 条") }}</span>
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
            column-resize-key="subscription-recent-logs"
            :row-class="(row) => (detailActiveId === row.id ? 'bg-soft' : '')"
            @row-click="selectDetailLog"
          >
            <template #cell-time="{ row }">
              <span class="sm:hidden">{{ formatTime(row.ts) }}</span>
              <span class="hidden sm:inline">{{ formatFullTime(row.ts) }}</span>
            </template>
            <template #cell-result="{ row }">
              <el-tag class="st-pill st-pill--dot" :class="ACTION_META[row.action].className">
                {{ ACTION_META[row.action].label }}
                <span class="mono font-normal opacity-70">{{ row.statusCode }}</span>
              </el-tag>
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
        <div class="flex w-full flex-wrap items-center justify-between gap-2">
          <UiButton
            v-if="detailItem && banPayloadFor(detailItem)"
            variant="danger-quiet"
            size="sm"
            @click="banInsight(detailItem)"
          >
            <ShieldBan class="h-3.5 w-3.5" />
            {{ t("加入黑名单") }}
          </UiButton>
          <UiButton variant="quiet" size="sm" @click="closeDetail">{{ t("关闭") }}</UiButton>
        </div>
      </template>
    </UiDialog>
    </template>
  </div>
</template>
