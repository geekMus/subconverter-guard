<script setup lang="ts">
import type { BlacklistType, RequestLogRecord, SubscriptionInsight } from "@shared/types";
import { Copy, Gauge, RefreshCw, Search, ShieldBan } from "lucide-vue-next";
import { computed, onMounted, ref, watch } from "vue";
import { api } from "../api";
import { copyToClipboard } from "../clipboard";
import { formatBytes, formatFullTime, formatTime } from "../format";
import { ensureIpGeo } from "../ipGeo";
import RequestLogDetail from "./RequestLogDetail.vue";
import EmptyState from "./ui/EmptyState.vue";
import UiDialog from "./ui/UiDialog.vue";
import UiSelect from "./ui/UiSelect.vue";
import UiButton from "./ui/UiButton.vue";

const emit = defineEmits<{
  quickBan: [payload: { type: BlacklistType; pattern: string; reason: string }];
  notify: [msg: string, tone?: "ok" | "err"];
}>();

const items = ref<SubscriptionInsight[]>([]);
const urlDialogItem = ref<SubscriptionInsight | null>(null);
const detailItem = ref<SubscriptionInsight | null>(null);
const detailLog = ref<RequestLogRecord | null>(null);
const detailLoading = ref(false);
const detailError = ref("");
let detailSeq = 0;
const loading = ref(false);
const query = ref("");
const SUBSCRIPTION_LIMIT = 500;
const DAY_MS = 86_400_000;
const hours = ref(24 * 30);
const HOURS_OPTIONS = [
  { value: "24", label: "近 24 小时" },
  { value: "168", label: "近 7 天" },
  { value: "720", label: "近 30 天" },
];
const hoursValue = computed({
  get: () => String(hours.value),
  set: (value: string) => {
    hours.value = Number(value);
  },
});

const hoursLabel = computed(() => {
  if (hours.value === 24) return "近 24 小时";
  if (hours.value === 168) return "近 7 天";
  if (hours.value === 720) return "近 30 天";
  return `近 ${hours.value} 小时`;
});

const filtered = computed(() => {
  const q = query.value.trim().toLowerCase();
  if (!q) return items.value;
  return items.value.filter(
    (item) =>
      item.subId.toLowerCase().includes(q) ||
      item.domains.some((d) => d.toLowerCase().includes(q)) ||
      item.subUrls.some((u) => u.toLowerCase().includes(q)),
  );
});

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
  if (!expire || expire <= 0) return { label: "未知", className: "" };
  const diff = expire * 1000 - Date.now();
  if (diff <= 0) return { label: "已过期", className: "st-pill--danger" };
  if (diff < DAY_MS) return { label: "不足 1 天", className: "st-pill--warn" };
  if (diff <= 7 * DAY_MS) {
    return { label: `${Math.ceil(diff / DAY_MS)} 天后到期`, className: "st-pill--warn" };
  }
  return { label: new Date(expire * 1000).toLocaleDateString("zh-CN"), className: "st-pill--ok" };
}

const emptyTitle = computed(() => (query.value.trim() ? "没有匹配的订阅" : "暂无订阅数据"));
const emptyDesc = computed(() =>
  query.value.trim()
    ? "换个订阅 ID、订阅地址或域名关键词试试"
    : "只有后端确认是订阅配置的请求才会出现在这里",
);

function trafficInfo(item: SubscriptionInsight) {
  const has = item.total != null && item.total > 0;
  if (!has) return null;
  const used = (item.upload ?? 0) + (item.download ?? 0);
  const percent = Math.max(0, Math.min(100, Math.round((used / (item.total ?? 1)) * 100)));
  return { used, total: item.total ?? 0, percent };
}

function firstUrl(item: SubscriptionInsight): string {
  return item.subUrls[0] ?? "";
}

function openUrlDialog(item: SubscriptionInsight) {
  urlDialogItem.value = item;
}

function openDetail(item: SubscriptionInsight) {
  const seq = ++detailSeq;
  detailItem.value = item;
  detailLog.value = null;
  detailError.value = "";
  detailLoading.value = true;
  if (!item.latestLogId) {
    detailLoading.value = false;
    detailError.value = "没有可用的请求日志";
    return;
  }
  api
    .logDetail(item.latestLogId)
    .then((log) => {
      if (seq !== detailSeq) return;
      detailLog.value = log;
      void ensureIpGeo([log.clientIp]);
    })
    .catch((err) => {
      if (seq !== detailSeq) return;
      detailError.value = err instanceof Error ? err.message : "未知错误";
    })
    .finally(() => {
      if (seq === detailSeq) detailLoading.value = false;
    });
}

function closeDetail() {
  detailSeq += 1;
  detailItem.value = null;
  detailLog.value = null;
  detailError.value = "";
  detailLoading.value = false;
}

function banFromDetail(payload: { type: BlacklistType; pattern: string; reason: string }) {
  closeDetail();
  emit("quickBan", payload);
}

function forwardNotify(msg: string, tone?: "ok" | "err") {
  emit("notify", msg, tone);
}

function banUrlFromDialog(url: string) {
  if (!urlDialogItem.value) return;
  const subId = urlDialogItem.value.subId;
  urlDialogItem.value = null;
  emit("quickBan", { type: "url", pattern: url, reason: `来自订阅统计 ${subId}` });
}

async function copyText(text: string) {
  try {
    await copyToClipboard(text);
    emit("notify", "已复制到剪贴板", "ok");
  } catch {
    emit("notify", "复制失败，请手动选中复制", "err");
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
      emit("notify", `加载订阅统计失败：${err instanceof Error ? err.message : "未知错误"}`, "err");
    }
  } finally {
    if (seq === loadSeq) loading.value = false;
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
  <div class="st-page st-page--fill">
    <section class="st-card st-stats-card" aria-label="订阅概览指标">
      <div class="st-stats-grid">
        <div class="st-stat-cell">
          <p class="st-stat-label">订阅总数</p>
          <p class="st-stat-value">{{ summary.total }}</p>
          <p class="st-stat-meta">
            {{
              summary.limited
                ? `${hoursLabel}内最近 ${SUBSCRIPTION_LIMIT} 个已确认订阅`
                : `${hoursLabel}内已确认的订阅 ID`
            }}
          </p>
        </div>
        <div class="st-stat-cell">
          <p class="st-stat-label">到期提醒</p>
          <p class="st-stat-value">
            {{ summary.expiringSoon }}
            <span class="st-stat-value__unit">/ {{ summary.expired }}</span>
          </p>
          <p class="st-stat-meta">7 天内到期 / 已过期</p>
        </div>
        <div class="st-stat-cell">
          <p class="st-stat-label">累计请求</p>
          <p class="st-stat-value">{{ summary.requests.toLocaleString() }}</p>
          <p class="st-stat-meta">已确认的订阅请求次数</p>
        </div>
        <div class="st-stat-cell">
          <p class="st-stat-label">有流量数据</p>
          <p class="st-stat-value">{{ summary.withTraffic }}</p>
          <p class="st-stat-meta">能读取到流量用量的订阅</p>
        </div>
      </div>
    </section>

    <div class="st-card st-toolbar-card">
      <div class="flex flex-wrap items-center gap-2">
        <div class="relative min-w-[200px] flex-1">
          <Search
            class="pointer-events-none absolute top-1/2 left-3 h-3.5 w-3.5 -translate-y-1/2 text-ink-3"
          />
          <input
            v-model="query"
            type="text"
            placeholder="搜索订阅 ID、订阅地址或域名"
            class="field pl-9"
          />
        </div>
        <div class="w-[134px] shrink-0">
          <UiSelect v-model="hoursValue" :options="HOURS_OPTIONS" aria-label="时间范围" />
        </div>
        <UiButton :disabled="loading" @click="load" variant="quiet" size="sm" class="shrink-0">
          <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': loading }" />
          刷新
        </UiButton>
      </div>
    </div>

    <div class="st-card st-table-card overflow-hidden">
      <div class="st-table-scroll overflow-x-auto">
        <table class="st-table w-full" :class="{ 'st-table--fill': !loading && filtered.length === 0 }">
          <thead>
            <tr>
              <th>订阅 ID / 域名</th>
              <th>订阅地址</th>
              <th class="hidden md:table-cell">请求</th>
              <th class="hidden md:table-cell">节点</th>
              <th>流量使用</th>
              <th>到期时间</th>
              <th class="hidden lg:table-cell">最近出现</th>
              <th class="hidden text-right sm:table-cell">操作</th>
            </tr>
          </thead>
          <tbody>
            <template v-if="loading && items.length === 0">
              <tr v-for="r in 5" :key="r">
                <td class="!py-3.5"><div class="st-skeleton h-3.5 w-40" /></td>
                <td class="!py-3.5"><div class="st-skeleton h-3.5 w-48" /></td>
                <td class="hidden !py-3.5 md:table-cell"><div class="st-skeleton h-3.5 w-12" /></td>
                <td class="hidden !py-3.5 md:table-cell"><div class="st-skeleton h-3.5 w-10" /></td>
                <td class="!py-3.5"><div class="st-skeleton h-3.5 w-32" /></td>
                <td class="!py-3.5"><div class="st-skeleton h-3.5 w-20" /></td>
                <td class="hidden !py-3.5 lg:table-cell"><div class="st-skeleton h-3.5 w-24" /></td>
                <td class="hidden !py-3.5 sm:table-cell"><div class="st-skeleton ml-auto h-3.5 w-7" /></td>
              </tr>
            </template>

            <tr
              v-for="item in filtered"
              v-else
              :key="item.subId"
              class="st-table__row cursor-pointer"
              @click="openDetail(item)"
            >
              <td class="min-w-0 align-top">
                <div class="st-sub-id-row flex items-center justify-between gap-2">
                  <div class="mono min-w-0 max-w-[96px] truncate font-medium text-ink sm:max-w-[260px]" :title="item.subId">
                    {{ item.subId }}
                  </div>
                  <div class="flex shrink-0 items-center gap-0.5">
                    <button
                      type="button"
                      class="st-icon-btn h-8 w-8"
                      title="复制订阅 ID"
                      aria-label="复制订阅 ID"
                      @click.stop="copyText(item.subId)"
                    >
                      <Copy class="h-3.5 w-3.5" />
                    </button>
                    <button
                      type="button"
                      class="st-icon-btn st-icon-btn--danger h-8 w-8 sm:hidden"
                      title="拉黑该订阅 ID"
                      aria-label="拉黑该订阅 ID"
                      @click.stop="emit('quickBan', { type: 'sub_id', pattern: item.subId, reason: '来自订阅统计' })"
                    >
                      <ShieldBan class="h-3.5 w-3.5" />
                    </button>
                  </div>
                </div>
                <div v-if="item.domains.length > 0" class="mt-1 flex flex-wrap gap-1">
                  <span
                    v-for="d in item.domains.slice(0, 2)"
                    :key="d"
                    class="mono text-[10.5px] text-ink-3"
                  >
                    {{ d }}
                  </span>
                </div>
              </td>
              <td class="min-w-[240px] max-w-[420px] align-top">
                <template v-if="item.subUrls.length > 0">
                  <div class="rounded-field border border-line bg-soft p-2.5">
                    <div class="mono break-all text-[11px] leading-relaxed text-ink">{{ firstUrl(item) }}</div>
                    <div class="mt-1.5 flex flex-wrap items-center gap-1">
                      <UiButton @click.stop="copyText(firstUrl(item))" variant="ghost" size="sm" class="h-7 px-2 text-[0.72rem]">
                        <Copy class="h-3 w-3" /> 复制地址
                      </UiButton>
                      <UiButton
                        @click.stop="emit('quickBan', { type: 'url', pattern: firstUrl(item), reason: '来自订阅统计' })"
                        variant="ghost"
                        size="sm"
                        class="h-7 px-2 text-[0.72rem] hover:text-danger"
                      >
                        <ShieldBan class="h-3 w-3" /> 拉黑地址
                      </UiButton>
                    </div>
                  </div>
                  <UiButton
                    v-if="item.subUrls.length > 1"
                    @click.stop="openUrlDialog(item)"
                    variant="ghost"
                    size="sm"
                    class="mt-1.5 h-7 px-2 text-[0.72rem]"
                  >
                    查看全部 {{ item.subUrls.length }} 个地址
                  </UiButton>
                </template>
                <span v-else class="text-ink-3">—</span>
              </td>
              <td class="mono hidden whitespace-nowrap text-ink md:table-cell">
                {{ item.requests }}
              </td>
              <td class="mono hidden whitespace-nowrap text-ink md:table-cell">
                <template v-if="item.nodeCount != null">{{ item.nodeCount }}</template>
                <span v-else class="text-ink-3">—</span>
              </td>
              <td class="st-sub-traffic min-w-[100px] sm:min-w-[150px]">
                <template v-if="trafficInfo(item)">
                  <div class="mono text-[10px] whitespace-nowrap text-ink-3">
                    {{ formatBytes(trafficInfo(item)!.used) }} / {{ formatBytes(trafficInfo(item)!.total) }}
                  </div>
                  <div class="mt-1.5 flex items-center gap-1.5">
                    <div class="h-1.5 min-w-0 flex-1 overflow-hidden rounded-full bg-sink">
                      <div
                        class="h-full rounded-full transition-[width]"
                        :class="
                          trafficInfo(item)!.percent >= 90
                            ? 'bg-danger'
                            : trafficInfo(item)!.percent >= 70
                              ? 'bg-warn'
                              : 'bg-brand-text'
                        "
                        :style="{ width: trafficInfo(item)!.percent + '%' }"
                      />
                    </div>
                    <span class="mono shrink-0 text-[10px] text-ink-3">{{ trafficInfo(item)!.percent }}%</span>
                  </div>
                </template>
                <span v-else class="text-ink-3">—</span>
              </td>
              <td class="whitespace-nowrap">
                <span class="st-pill" :class="expiryMeta(item.expire).className">
                  {{ expiryMeta(item.expire).label }}
                </span>
              </td>
              <td class="mono hidden whitespace-nowrap text-[11px] text-ink-3 lg:table-cell">
                {{ formatTime(item.lastSeen) }}
              </td>
              <td class="hidden text-right sm:table-cell">
                <button
                  type="button"
                  class="st-icon-btn st-icon-btn--danger h-8 w-8"
                  title="拉黑该订阅 ID"
                  aria-label="拉黑该订阅 ID"
                  @click.stop="emit('quickBan', { type: 'sub_id', pattern: item.subId, reason: '来自订阅统计' })"
                >
                  <ShieldBan class="h-3.5 w-3.5" />
                </button>
              </td>
            </tr>

            <tr v-if="!loading && filtered.length === 0">
              <td colspan="8" class="!p-0">
                <EmptyState :icon="Gauge" :title="emptyTitle" :description="emptyDesc" />
              </td>
            </tr>
          </tbody>
        </table>
      </div>
    </div>

    <UiDialog
      :open="Boolean(urlDialogItem)"
      title="订阅地址"
      :description="urlDialogItem ? `订阅 ID：${urlDialogItem.subId} · 共 ${urlDialogItem.subUrls.length} 个地址` : undefined"
      size="xl"
      @update:open="(open) => !open && (urlDialogItem = null)"
    >
      <div v-if="urlDialogItem" class="space-y-2.5">
        <div
          v-for="u in urlDialogItem.subUrls"
          :key="u"
          class="rounded-field border border-line bg-soft p-3"
        >
          <div class="mono break-all text-[11px] leading-relaxed text-ink">{{ u }}</div>
          <div class="mt-2 flex flex-wrap items-center gap-1">
            <UiButton @click="copyText(u)" variant="ghost" size="sm" class="h-7 px-2 text-[0.72rem]">
              <Copy class="h-3 w-3" /> 复制地址
            </UiButton>
            <UiButton
              @click="banUrlFromDialog(u)"
              variant="ghost"
              size="sm"
              class="h-7 px-2 text-[0.72rem] hover:text-danger"
            >
              <ShieldBan class="h-3 w-3" /> 拉黑地址
            </UiButton>
          </div>
        </div>
      </div>
    </UiDialog>

    <UiDialog
      :open="detailItem !== null"
      title="订阅详情"
      :subtitle="detailItem ? '订阅 ID：' + detailItem.subId + ' · 最近请求 ' + formatFullTime(detailItem.lastSeen) : undefined"
      size="xl"
      @update:open="(open) => !open && closeDetail()"
    >
      <div v-if="detailItem" class="space-y-6 text-xs">
        <div class="flex flex-wrap items-center gap-2">
          <span class="st-pill st-pill--dot st-pill--ok">订阅响应</span>
          <span class="st-pill">
            请求 <span class="mono text-ink">{{ detailItem.requests.toLocaleString() }}</span> 次
          </span>
          <span v-if="detailItem.nodeCount != null" class="st-pill" title="后端返回的订阅配置中的节点数量">
            节点 <span class="mono text-ink">{{ detailItem.nodeCount }}</span>
          </span>
          <span v-if="trafficInfo(detailItem)" class="st-pill">
            流量
            <span class="mono text-ink">
              {{ formatBytes(trafficInfo(detailItem)!.used) }} / {{ formatBytes(trafficInfo(detailItem)!.total) }}
            </span>
          </span>
          <span class="st-pill" :class="expiryMeta(detailItem.expire).className">
            到期 {{ expiryMeta(detailItem.expire).label }}
          </span>
          <span class="st-pill">
            首次 <span class="mono text-ink">{{ formatTime(detailItem.firstSeen) }}</span>
          </span>
        </div>

        <section class="space-y-2.5">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <p class="st-rule-title">最近一次请求</p>
            <span v-if="detailLog" class="mono text-[10.5px] text-ink-3">
              日志 #{{ detailLog.id }} · {{ formatFullTime(detailLog.ts) }}
            </span>
          </div>
          <p v-if="detailLoading" class="text-ink-3">正在加载最近一次请求详情...</p>
          <div
            v-else-if="detailError"
            class="rounded-field border border-line bg-soft px-3 py-2 text-danger"
          >
            加载请求详情失败：{{ detailError }}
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
            variant="danger-quiet"
            size="sm"
            @click="detailItem && banFromDetail({ type: 'sub_id', pattern: detailItem.subId, reason: '来自订阅统计' })"
          >
            <ShieldBan class="h-3.5 w-3.5" />
            拉黑订阅 ID
          </UiButton>
          <UiButton variant="quiet" size="sm" @click="closeDetail">关闭</UiButton>
        </div>
      </template>
    </UiDialog>
  </div>
</template>
