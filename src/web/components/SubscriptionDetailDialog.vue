<script setup lang="ts">
import { localeTag, t } from "@shared/i18n";
import type { BlacklistType, RequestLogRecord, SubscriptionInsight } from "@shared/types";
import { Check, ChevronRight, Copy, Lock, ShieldBan } from "lucide-vue-next";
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
import { ACTION_META, formatBytes, formatClock, formatFullTime, formatLatencyMs, formatTime } from "../format";
import { ensureIpGeo } from "../ipGeo";
import { useTableColumns } from "../tableColumns";
import RequestLogDetail from "./RequestLogDetail.vue";
import DataTable from "./ui/DataTable.vue";
import type { DataTableColumn } from "./ui/dataTable";
import MobileCard from "./ui/MobileCard.vue";
import TableColumnFilter from "./ui/TableColumnFilter.vue";
import UiButton from "./ui/UiButton.vue";
import UiDialog from "./ui/UiDialog.vue";

const props = defineProps<{
  open: boolean;
  item?: SubscriptionInsight | null;
  subscriptionKey?: string | null;
}>();

const emit = defineEmits<{
  "update:open": [open: boolean];
  quickBan: [payload: { type: BlacklistType; pattern: string; reason: string }];
  notify: [msg: string, tone?: "ok" | "err"];
  closed: [];
}>();

const { isCopied, markCopied } = useCopyFeedback();
const { unlockSubscriptionUrls } = useStarStatus();

function unlockMaskedUrls() {
  void unlockSubscriptionUrls((msg, tone) => emit("notify", msg, tone));
}

const detailItem = ref<SubscriptionInsight | null>(null);
const detailLog = ref<RequestLogRecord | null>(null);
const detailLogs = ref<RequestLogRecord[]>([]);
const detailActiveId = ref<number | null>(null);
const detailLoading = ref(false);
const detailError = ref("");
const detailLogsLoading = ref(false);
const detailLogsError = ref("");
const resolving = ref(false);
const resolveError = ref("");
let detailSeq = 0;
let resolveSeq = 0;

function displayTitle(item: SubscriptionInsight): string {
  if (item.subId && isMaskedUrl(item.subId) && item.domains[0]) {
    return `${item.domains[0]} · ${item.subId}`;
  }
  return item.subId || item.subUrls[0] || item.domains[0] || t("未知订阅");
}

function trafficInfo(item: SubscriptionInsight) {
  const has = item.total != null && item.total > 0;
  if (!has) return null;
  const used = (item.upload ?? 0) + (item.download ?? 0);
  const percent = Math.max(0, Math.min(100, Math.round((used / (item.total ?? 1)) * 100)));
  return { used, total: item.total ?? 0, percent };
}

function expiryMeta(expire: number | null): { label: string; className: string } {
  if (!expire || expire <= 0) return { label: t("未知"), className: "" };
  const diff = expire * 1000 - Date.now();
  if (diff <= 0) return { label: t("已过期"), className: "st-pill--danger" };
  if (diff < 86_400_000) return { label: t("不足 1 天"), className: "st-pill--warn" };
  if (diff <= 7 * 86_400_000) {
    return {
      label: t("{count} 天后到期", { count: Math.ceil(diff / 86_400_000) }),
      className: "st-pill--warn",
    };
  }
  return {
    label: new Date(expire * 1000).toLocaleDateString(localeTag()),
    className: "st-pill--ok",
  };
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

function banDetailUrl(url: string) {
  if (!detailItem.value) return;
  banFromDetail({
    type: "url",
    pattern: url,
    reason: t("来自订阅统计 {id}", { id: displayTitle(detailItem.value) }),
  });
}

function banFromDetail(payload: { type: BlacklistType; pattern: string; reason: string }) {
  emit("quickBan", payload);
}

function forwardNotify(msg: string, tone?: "ok" | "err") {
  emit("notify", msg, tone);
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

function loadDetail(item: SubscriptionInsight) {
  const seq = ++detailSeq;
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
  const logParams = item.subId && !isMaskedUrl(item.subId)
    ? { subId: item.subId, pageSize: 50 }
    : item.subUrls[0] && !isMaskedUrl(item.subUrls[0])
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

function matchesSubscription(item: SubscriptionInsight, key: string): boolean {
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

async function handleDetailMaskRefresh() {
  if (!props.open || !detailItem.value) return;
  const prev = detailItem.value;
  const activeLogId = detailActiveId.value || prev.latestLogId;
  const seq = ++resolveSeq;
  try {
    const list = await api.subscriptions(24 * 30, 500);
    if (seq !== resolveSeq || !props.open) return;
    const refreshed =
      list.find((entry) => prev.latestLogId > 0 && entry.latestLogId === prev.latestLogId) ??
      list.find((entry) => matchesSubscription(entry, prev.key)) ??
      (props.subscriptionKey ? list.find((entry) => matchesSubscription(entry, props.subscriptionKey!)) : undefined) ??
      list.find(
        (entry) =>
          entry.domains[0] &&
          entry.domains[0] === prev.domains[0] &&
          entry.requests === prev.requests &&
          entry.subUrls.length === prev.subUrls.length,
      );
    if (refreshed) {
      loadDetail(refreshed);
      return;
    }
  } catch {
    // Fall through to refresh the active log detail below.
  }
  if (seq !== resolveSeq || !props.open) return;
  if (activeLogId) {
    loadDetail(prev);
  }
}

onMounted(() => {
  window.addEventListener(STAR_STATUS_EVENT, handleDetailMaskRefresh);
  window.addEventListener(URL_MASK_EVENT, handleDetailMaskRefresh);
});

onBeforeUnmount(() => {
  window.removeEventListener(STAR_STATUS_EVENT, handleDetailMaskRefresh);
  window.removeEventListener(URL_MASK_EVENT, handleDetailMaskRefresh);
});

async function resolveAndLoad() {
  const seq = ++resolveSeq;
  resolveError.value = "";
  resolving.value = false;
  clearDetailData();
  let target = props.item ?? null;
  const key = props.subscriptionKey?.trim() ?? "";
  if (!target && key) {
    resolving.value = true;
    try {
      const list = await api.subscriptions(24 * 30, 500);
      if (seq !== resolveSeq) return;
      target = list.find((entry) => matchesSubscription(entry, key)) ?? null;
    } catch (err) {
      if (seq !== resolveSeq) return;
      resolveError.value = t("加载订阅统计失败：{reason}", {
        reason: err instanceof Error ? err.message : t("未知错误"),
      });
      resolving.value = false;
      return;
    }
    if (seq !== resolveSeq) return;
    resolving.value = false;
    if (!target) {
      resolveError.value = t("未找到对应的订阅记录");
      return;
    }
  }
  if (seq !== resolveSeq) return;
  if (target) loadDetail(target);
}

watch(
  () => [props.open, props.item, props.subscriptionKey] as const,
  ([open]) => {
    if (open) {
      void resolveAndLoad();
    } else {
      resolveSeq += 1;
      detailSeq += 1;
    }
  },
  { immediate: true },
);

function onClosed() {
  if (props.open) return;
  resolveSeq += 1;
  detailSeq += 1;
  clearDetailData();
  resolving.value = false;
  resolveError.value = "";
  emit("closed");
}
</script>

<template>
  <UiDialog
    :open="open"
    :title="t('订阅详情')"
    :description="detailItem ? t('订阅：{id} · 最近请求 {time}', { id: displayTitle(detailItem), time: formatFullTime(detailItem.lastSeen) }) : undefined"
    size="xl"
    @update:open="emit('update:open', $event)"
    @closed="onClosed"
  >
    <div v-if="resolving" class="py-8 text-center text-sm text-ink-3">{{ t("正在加载订阅统计...") }}</div>
    <div v-else-if="resolveError" class="rounded-field border border-line bg-soft px-3 py-2 text-sm text-danger">{{ resolveError }}</div>
    <div v-else-if="detailItem" class="space-y-6 text-xs">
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
          <p class="st-rule-title">{{ t("订阅链接（{count}）", { count: detailItem.subUrls.length }) }}</p>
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
                v-if="!isMaskedUrl(u)"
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
                v-if="!isMaskedUrl(u)"
                @click="banDetailUrl(u)"
                variant="ghost"
                size="sm"
                class="h-7 px-2 text-[0.72rem] hover:text-danger"
              >
                <ShieldBan class="h-3 w-3" /> {{ t("加入黑名单") }}
              </UiButton>
              <UiButton
                v-else
                @click="unlockMaskedUrls"
                variant="ghost"
                size="sm"
                class="h-7 px-2 text-[0.72rem]"
              >
                <Lock class="h-3 w-3" /> {{ t("解锁") }}
              </UiButton>
            </div>
          </div>
        </div>
        <p v-else class="text-ink-3">{{ t("未记录订阅链接") }}</p>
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
      <UiButton variant="quiet" size="sm" @click="emit('update:open', false)">{{ t("关闭") }}</UiButton>
    </template>
  </UiDialog>
</template>
