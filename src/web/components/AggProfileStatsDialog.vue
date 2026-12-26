<script setup lang="ts">
import { t } from "@shared/i18n";
import type {
  AggProfileAccessLog,
  AggProfileLogsResponse,
  AggProfileStatsResponse,
  AggProfileView,
  ShortLinkRecord,
} from "@shared/types";
import {
  Check,
  Copy,
  RefreshCw,
  RotateCcw,
  Search,
  Trash2,
} from "lucide-vue-next";
import { computed, onBeforeUnmount, reactive, ref, watch } from "vue";
import { api } from "../api";
import { copyToClipboard } from "../clipboard";
import { ensureIpGeo, ipGeoText } from "../ipGeo";
import { useCopyFeedback } from "../composables/useCopyFeedback";
import { formatFullTime, formatTime } from "../format";
import ConfirmDialog from "./ui/ConfirmDialog.vue";
import EmptyState from "./ui/EmptyState.vue";
import UiButton from "./ui/UiButton.vue";
import UiDialog from "./ui/UiDialog.vue";
import UiPagination from "./ui/UiPagination.vue";
import UiSegmented from "./ui/UiSegmented.vue";
import UiSelect from "./ui/UiSelect.vue";
import UiSwitch from "./ui/UiSwitch.vue";

const props = withDefaults(
  defineProps<{
    open: boolean;
    profile: AggProfileView | null;
    publicBaseUrl: string;
  }>(),
  {
    publicBaseUrl: "",
  },
);

const emit = defineEmits<{
  "update:open": [open: boolean];
  notify: [msg: string, tone?: "ok" | "err"];
  changed: [];
  openPublicSettings: [section?: "services" | "shortlink" | "base-url"];
}>();

const { isCopied, markCopied, clearCopyFeedback } = useCopyFeedback();

const activeTab = ref("links");
const statsLoading = ref(false);
const statsError = ref("");
const stats = ref<AggProfileStatsResponse | null>(null);

const logsLoading = ref(false);
const logsError = ref("");
const logsData = ref<AggProfileLogsResponse>({ items: [], total: 0, page: 1, pageSize: 20 });
const logsSearch = ref("");
const logsVia = ref("");
const logsPage = ref(1);
const logsPageSize = ref(20);

const togglingDirect = ref(false);
const togglingLinkIds = reactive(new Set<number>());
const pendingDeleteLink = ref<ShortLinkRecord | null>(null);
const deletingLink = ref(false);
const clearShortLinksOpen = ref(false);
const clearingShortLinks = ref(false);
const resetTokenOpen = ref(false);
const resettingToken = ref(false);
const clearLogsOpen = ref(false);
const clearingLogs = ref(false);

let statsSeq = 0;
let logsSeq = 0;
let searchDebounceTimer: ReturnType<typeof setTimeout> | null = null;

const normalizedBaseUrl = computed(() => props.publicBaseUrl.trim().replace(/\/+$/, ""));
const hasPublicBase = computed(() => Boolean(normalizedBaseUrl.value));

const hasLegacyShortLinks = computed(
  () =>
    Boolean(stats.value?.shortLinks.length) ||
    Boolean(stats.value?.byVia.some((item) => item.name === "short_link")),
);

const tabOptions = computed(() => [
  {
    value: "links",
    label: t("统计概览"),
  },
  {
    value: "logs",
    label: t("订阅日志 ({count})", { count: logsData.value.total }),
  },
]);

const viaOptions = computed(() => [
  { value: "", label: t("全部方式") },
  { value: "direct", label: t("直接订阅") },
  { value: "convert", label: t("规则转换") },
  ...(hasLegacyShortLinks.value ? [{ value: "short_link", label: t("历史短链") }] : []),
]);

const maxDailyCount = computed(() => {
  const list = stats.value?.dailyTrend ?? [];
  return list.reduce((max, item) => Math.max(max, item.count), 1);
});

const viaTotal = computed(() =>
  (stats.value?.byVia ?? []).reduce((sum, item) => sum + item.count, 0),
);

const formatTotal = computed(() =>
  (stats.value?.byFormat ?? []).reduce((sum, item) => sum + item.count, 0),
);

const directEnabled = computed(() => stats.value?.directLinkEnabled ?? props.profile?.enabled ?? false);

const directFullUrl = computed(() => {
  const path = stats.value?.directLink ?? props.profile?.link ?? "";
  if (!path) return "";
  return normalizedBaseUrl.value ? `${normalizedBaseUrl.value}${path}` : path;
});

function percentOf(count: number, total: number): number {
  if (total <= 0) return 0;
  return Math.min(100, Math.round((count / total) * 100));
}

function viaLabel(via: string): string {
  switch (via) {
    case "short_link":
      return t("短链订阅");
    case "convert":
      return t("规则转换");
    default:
      return t("直接订阅");
  }
}

function viaColorClass(via: string): string {
  switch (via) {
    case "short_link":
      return "is-brand";
    case "convert":
      return "is-ok";
    default:
      return "is-violet";
  }
}

function viaPillClass(via: string): string {
  switch (via) {
    case "short_link":
      return "st-pill--accent";
    case "convert":
      return "st-pill--ok";
    default:
      return "";
  }
}

function formatColorClass(format: string, index: number): string {
  switch (format.toLowerCase()) {
    case "clash":
    case "mihomo":
      return "is-brand";
    case "singbox":
    case "sing-box":
      return "is-violet";
    case "base64":
    case "mixed":
    case "shadowrocket":
      return "is-ok";
    case "uri":
    case "plain":
      return "is-cyan";
    default:
      return index % 2 === 0 ? "is-warn" : "is-brand";
  }
}

function formatDisplayName(format: string): string {
  const key = format.toLowerCase();
  if (!key || key === "auto") return "AUTO";
  return format.toUpperCase();
}

function shortLinkStatus(link: ShortLinkRecord): { label: string; className: string } {
  if (!link.enabled) return { label: t("已禁用"), className: "" };
  if (link.expiresAt <= Date.now()) return { label: t("已过期"), className: "st-pill--warn" };
  return { label: t("有效"), className: "st-pill--ok" };
}

function shortLinkTypeLabel(link: ShortLinkRecord): string {
  return link.targetPath.startsWith("/agg/") ? t("直接聚合") : t("规则转换");
}

function shortLinkFullUrl(link: ShortLinkRecord): string {
  const path = `/d/${link.code}`;
  return normalizedBaseUrl.value ? `${normalizedBaseUrl.value}${path}` : path;
}

function formatShortDate(ymd: string): string {
  return ymd.length >= 10 ? ymd.slice(5) : ymd;
}

function clearSearchTimer() {
  if (searchDebounceTimer !== null) {
    clearTimeout(searchDebounceTimer);
    searchDebounceTimer = null;
  }
}

async function loadStats() {
  const id = props.profile?.id;
  if (!props.open || id == null) return;
  const seq = ++statsSeq;
  statsLoading.value = true;
  statsError.value = "";
  try {
    const res = await api.aggProfileStats(id);
    if (seq !== statsSeq) return;
    stats.value = res;
  } catch (err) {
    if (seq !== statsSeq) return;
    statsError.value = err instanceof Error ? err.message : t("加载订阅统计失败");
  } finally {
    if (seq === statsSeq) statsLoading.value = false;
  }
}

async function loadLogs() {
  const id = props.profile?.id;
  if (!props.open || id == null) return;
  const seq = ++logsSeq;
  logsLoading.value = true;
  logsError.value = "";
  try {
    const res = await api.aggProfileLogs(id, {
      page: logsPage.value,
      pageSize: logsPageSize.value,
      via: logsVia.value || undefined,
      query: logsSearch.value.trim() || undefined,
    });
    if (seq !== logsSeq) return;
    logsData.value = res;
    void ensureIpGeo(res.items.map((item) => item.clientIp).filter(Boolean));
  } catch (err) {
    if (seq !== logsSeq) return;
    logsError.value = err instanceof Error ? err.message : t("加载订阅日志失败");
  } finally {
    if (seq === logsSeq) logsLoading.value = false;
  }
}

watch(
  () => [props.open, props.profile?.id] as const,
  ([open]) => {
    clearSearchTimer();
    if (!open) return;
    activeTab.value = "links";
    logsSearch.value = "";
    logsVia.value = "";
    logsPage.value = 1;
    stats.value = null;
    clearCopyFeedback();
    void loadStats();
    void loadLogs();
  },
);

watch([logsVia, logsPage, logsPageSize], () => {
  if (props.open && props.profile) void loadLogs();
});

watch(logsSearch, () => {
  if (!props.open || !props.profile) return;
  clearSearchTimer();
  searchDebounceTimer = setTimeout(() => {
    searchDebounceTimer = null;
    logsPage.value = 1;
    void loadLogs();
  }, 280);
});

onBeforeUnmount(() => {
  clearSearchTimer();
});

function applyLogSearch() {
  clearSearchTimer();
  logsPage.value = 1;
  void loadLogs();
}

async function copyText(text: string, key: string, msg: string) {
  if (!text) return;
  try {
    await copyToClipboard(text);
    markCopied(key);
    emit("notify", msg, "ok");
  } catch {
    emit("notify", t("复制失败，请手动复制"), "err");
  }
}

async function toggleDirectEnabled(enabled: boolean) {
  const id = props.profile?.id;
  if (id == null || togglingDirect.value) return;
  togglingDirect.value = true;
  try {
    await api.updateAggProfile(id, { enabled });
    emit("notify", enabled ? t("已启用基础直链") : t("已停用基础直链"), "ok");
    await loadStats();
    emit("changed");
  } catch (err) {
    emit(
      "notify",
      t("更新分组状态失败：{reason}", {
        reason: err instanceof Error ? err.message : t("未知错误"),
      }),
      "err",
    );
  } finally {
    togglingDirect.value = false;
  }
}

async function confirmResetToken() {
  const profile = props.profile;
  if (!profile || resettingToken.value) return;
  resettingToken.value = true;
  try {
    await api.resetAggProfileToken(profile.id);
    resetTokenOpen.value = false;
    emit("notify", t("已重置匿名订阅链接"), "ok");
    await loadStats();
    emit("changed");
  } catch (err) {
    emit(
      "notify",
      t("重置链接失败：{reason}", {
        reason: err instanceof Error ? err.message : t("未知错误"),
      }),
      "err",
    );
  } finally {
    resettingToken.value = false;
  }
}

async function toggleShortLink(link: ShortLinkRecord, enabled: boolean) {
  if (togglingLinkIds.has(link.id)) return;
  togglingLinkIds.add(link.id);
  try {
    await api.updateShortLink(link.id, { enabled });
    emit("notify", enabled ? t("已启用短链") : t("已禁用短链"), "ok");
    await loadStats();
    emit("changed");
  } catch (err) {
    emit(
      "notify",
      t("更新短链状态失败：{reason}", {
        reason: err instanceof Error ? err.message : t("未知错误"),
      }),
      "err",
    );
  } finally {
    togglingLinkIds.delete(link.id);
  }
}

async function confirmDeleteShortLink() {
  const target = pendingDeleteLink.value;
  if (!target || deletingLink.value) return;
  deletingLink.value = true;
  try {
    await api.deleteShortLink(target.id);
    pendingDeleteLink.value = null;
    emit("notify", t("已删除短链 /d/{code}", { code: target.code }), "ok");
    await loadStats();
    emit("changed");
  } catch (err) {
    emit(
      "notify",
      t("删除短链失败：{reason}", {
        reason: err instanceof Error ? err.message : t("未知错误"),
      }),
      "err",
    );
  } finally {
    deletingLink.value = false;
  }
}

async function confirmClearShortLinks() {
  const id = props.profile?.id;
  if (id == null || clearingShortLinks.value) return;
  clearingShortLinks.value = true;
  try {
    await api.clearAggProfileShortLinks(id);
    clearShortLinksOpen.value = false;
    emit("notify", t("已撤销全部短链"), "ok");
    await loadStats();
    emit("changed");
  } catch (err) {
    emit(
      "notify",
      t("撤销短链失败：{reason}", {
        reason: err instanceof Error ? err.message : t("未知错误"),
      }),
      "err",
    );
  } finally {
    clearingShortLinks.value = false;
  }
}

async function confirmClearLogs() {
  const id = props.profile?.id;
  if (id == null || clearingLogs.value) return;
  clearingLogs.value = true;
  try {
    await api.clearAggProfileLogs(id);
    clearLogsOpen.value = false;
    logsPage.value = 1;
    emit("notify", t("已清空订阅日志"), "ok");
    await Promise.all([loadStats(), loadLogs()]);
  } catch (err) {
    emit(
      "notify",
      t("清空日志失败：{reason}", {
        reason: err instanceof Error ? err.message : t("未知错误"),
      }),
      "err",
    );
  } finally {
    clearingLogs.value = false;
  }
}

function logRowKey(row: AggProfileAccessLog): number {
  return row.id;
}
</script>

<template>
  <UiDialog
    :open="open"
    :title="profile ? t('订阅统计与日志 · {name}', { name: profile.name }) : t('订阅统计与日志')"
    :description="t('查看匿名订阅链接状态、拉取趋势与每次订阅的具体时间')"
    size="xl"
    @update:open="emit('update:open', $event)"
  >
    <div v-if="profile" class="st-agg-stats-dialog">
      <!-- 4-cell KPI strip -->
      <div class="st-agg-stats-kpis">
        <div class="st-agg-stats-kpi">
          <span class="st-agg-stats-kpi-label">{{ t("订阅状态") }}</span>
          <strong class="text-[1.1rem] font-bold leading-tight text-ink">
            {{ directEnabled ? t("启用中") : t("已停用") }}
          </strong>
          <span class="text-[11px] text-ink-3">
            {{ profile.ruleConfigUrl ? t("已启用默认规则") : t("直接聚合输出") }}
          </span>
        </div>
        <div class="st-agg-stats-kpi">
          <span class="st-agg-stats-kpi-label">{{ t("累计拉取") }}</span>
          <strong class="mono text-[1.25rem] font-bold leading-tight text-ink">
            {{ stats?.totalAccessCount ?? profile.accessCount }}
          </strong>
          <span class="text-[11px] text-ink-3">
            {{ t("近 24h {day} · 近 7d {week}", { day: stats?.access24h ?? 0, week: stats?.access7d ?? 0 }) }}
          </span>
        </div>
        <div class="st-agg-stats-kpi">
          <span class="st-agg-stats-kpi-label">{{ t("独立访问 IP") }}</span>
          <strong class="mono text-[1.25rem] font-bold leading-tight text-ink">
            {{ stats?.uniqueIps7d ?? 0 }}
          </strong>
          <span class="text-[11px] text-ink-3">
            {{ t("累计 {total} 个", { total: stats?.uniqueIpsTotal ?? 0 }) }}
          </span>
        </div>
        <div class="st-agg-stats-kpi">
          <span class="st-agg-stats-kpi-label">{{ t("最近订阅时间") }}</span>
          <strong class="mono text-[13px] font-semibold leading-snug text-ink">
            {{ (stats?.lastAccessAt ?? profile.lastAccessAt) ? formatFullTime(stats?.lastAccessAt ?? profile.lastAccessAt!) : t("尚未订阅") }}
          </strong>
          <span class="text-[11px] text-ink-3">
            {{ (stats?.lastAccessAt ?? profile.lastAccessAt) ? formatTime(stats?.lastAccessAt ?? profile.lastAccessAt!) : "—" }}
          </span>
        </div>
      </div>

      <div class="flex flex-wrap items-center justify-between gap-2">
        <UiSegmented v-model="activeTab" :options="tabOptions" />
        <UiButton
          variant="ghost"
          size="sm"
          :disabled="statsLoading || logsLoading"
          @click="loadStats(); loadLogs()"
        >
          <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': statsLoading || logsLoading }" />
          {{ t("刷新数据") }}
        </UiButton>
      </div>

      <!-- Tab 1: Issued Links & Breakdown -->
      <div v-if="activeTab === 'links'" class="space-y-3">
        <p v-if="statsError" class="rounded-field bg-danger-soft px-3 py-2 text-xs text-danger">{{ statsError }}</p>

        <!-- Anonymous subscription link with reset/toggle controls -->
        <section class="st-agg-stats-panel">
          <div class="st-agg-stats-panel-head">
            <div class="flex flex-wrap items-center gap-2">
              <span class="text-xs font-semibold text-ink">{{ t("匿名订阅链接") }}</span>
              <el-tag
                class="st-pill st-pill--dot st-pill--compact"
                :class="directEnabled ? 'st-pill--ok' : ''"
              >
                {{ directEnabled ? t("有效") : t("已停用") }}
              </el-tag>
            </div>
            <div class="flex flex-wrap items-center gap-2">
              <UiSwitch
                :model-value="directEnabled"
                :disabled="togglingDirect"
                :label="directEnabled ? t('停用分组') : t('启用分组')"
                @update:model-value="(val) => toggleDirectEnabled(Boolean(val))"
              />
              <UiButton
                variant="danger-quiet"
                size="sm"
                @click="resetTokenOpen = true"
              >
                <RotateCcw class="h-3.5 w-3.5" />
                {{ t("重置作废") }}
              </UiButton>
            </div>
          </div>
          <div v-if="hasPublicBase" class="st-agg-stats-link-row">
            <code class="mono min-w-0 flex-1 break-all text-xs text-ink">{{ directFullUrl }}</code>
            <UiButton
              variant="quiet"
              size="sm"
              class="shrink-0"
              @click="copyText(directFullUrl, 'stats:direct', t('已复制基础直链'))"
            >
              <Check v-if="isCopied('stats:direct')" class="h-3.5 w-3.5 text-ok" />
              <Copy v-else class="h-3.5 w-3.5" />
              {{ isCopied("stats:direct") ? t("已复制") : t("复制") }}
            </UiButton>
          </div>
          <div v-else class="flex flex-wrap items-center justify-between gap-2 text-xs text-ink-2">
            <span>{{ t("配置公开访问地址后可复制完整直链。") }}</span>
            <UiButton
              variant="quiet"
              size="sm"
              @click="emit('update:open', false); emit('openPublicSettings', 'base-url')"
            >
              {{ t("去配置") }}
            </UiButton>
          </div>
        </section>

        <!-- Legacy short links (only shown when historical records exist) -->
        <section v-if="stats && stats.shortLinks.length > 0" class="st-agg-stats-panel">
          <div class="st-agg-stats-panel-head">
            <span class="text-xs font-semibold text-ink">
              {{ t("历史短链 ({active}/{total})", { active: stats.activeShortLinkCount, total: stats.totalShortLinkCount }) }}
            </span>
            <UiButton
              variant="danger-quiet"
              size="sm"
              @click="clearShortLinksOpen = true"
            >
              <Trash2 class="h-3.5 w-3.5" />
              {{ t("全部撤销") }}
            </UiButton>
          </div>
          <div class="st-agg-short-list">
            <div v-for="link in stats.shortLinks" :key="link.id" class="st-agg-short-row">
              <div class="min-w-0 flex-1 space-y-1">
                <div class="flex flex-wrap items-center gap-1.5">
                  <code class="mono text-xs font-semibold text-ink">/d/{{ link.code }}</code>
                  <el-tag class="st-pill st-pill--compact" :class="shortLinkStatus(link).className">
                    {{ shortLinkStatus(link).label }}
                  </el-tag>
                  <el-tag class="st-pill st-pill--compact">
                    {{ shortLinkTypeLabel(link) }}
                  </el-tag>
                  <span v-if="link.note" class="truncate text-[11.5px] text-ink-2">{{ link.note }}</span>
                </div>
                <p class="text-[11px] text-ink-3">
                  {{
                    t("拉取 {count} 次 · 最近 {last} · 到期 {exp}", {
                      count: link.accessCount,
                      last: link.lastAccessedAt ? formatFullTime(link.lastAccessedAt) : t("尚未访问"),
                      exp: formatFullTime(link.expiresAt),
                    })
                  }}
                </p>
              </div>
              <div class="flex shrink-0 flex-wrap items-center gap-1.5">
                <UiSwitch
                  :model-value="link.enabled"
                  :disabled="togglingLinkIds.has(link.id)"
                  :label="link.enabled ? t('禁用短链') : t('启用短链')"
                  @update:model-value="(val) => toggleShortLink(link, Boolean(val))"
                />
                <UiButton
                  v-if="hasPublicBase"
                  variant="ghost"
                  size="sm"
                  @click="copyText(shortLinkFullUrl(link), `stats:sl:${link.id}`, t('已复制短链地址'))"
                >
                  <Check v-if="isCopied(`stats:sl:${link.id}`)" class="h-3.5 w-3.5 text-ok" />
                  <Copy v-else class="h-3.5 w-3.5" />
                  {{ isCopied(`stats:sl:${link.id}`) ? t("已复制") : t("复制") }}
                </UiButton>
                <UiButton
                  variant="danger-quiet"
                  size="sm"
                  @click="pendingDeleteLink = link"
                >
                  <Trash2 class="h-3.5 w-3.5" />
                  {{ t("撤销") }}
                </UiButton>
              </div>
            </div>
          </div>
        </section>

        <!-- 7-day trend + styled breakdowns -->
        <section v-if="stats" class="grid grid-cols-1 gap-3 md:grid-cols-2">
          <div class="st-agg-stats-panel">
            <div class="st-agg-stats-panel-head">
              <span class="text-xs font-semibold text-ink">{{ t("近 7 天订阅趋势") }}</span>
              <span class="mono text-[11px] text-ink-3">{{ t("近 7d {count} 次", { count: stats.access7d }) }}</span>
            </div>
            <div class="st-agg-trend">
              <div
                v-for="item in stats.dailyTrend"
                :key="item.date"
                class="st-agg-trend-col"
                :title="`${item.date}: ${item.count}`"
              >
                <span class="mono st-agg-trend-val">{{ item.count > 0 ? item.count : "" }}</span>
                <div class="st-agg-trend-track">
                  <div
                    class="st-agg-trend-bar"
                    :style="{ height: item.count > 0 ? `${Math.max(10, Math.round((item.count / maxDailyCount) * 100))}%` : '0%' }"
                  />
                </div>
                <span class="mono st-agg-trend-date">{{ formatShortDate(item.date) }}</span>
              </div>
            </div>
          </div>

          <div class="st-agg-stats-panel">
            <div class="st-agg-stats-panel-head">
              <span class="text-xs font-semibold text-ink">{{ t("格式与方式分布") }}</span>
            </div>
            <div class="st-dist-sections">
              <div class="st-dist-group">
                <p class="st-dist-heading">{{ t("访问方式") }}</p>
                <div v-if="stats.byVia.length > 0" class="st-dist-list">
                  <div v-for="item in stats.byVia" :key="item.name" class="st-dist-row">
                    <div class="st-dist-row-head">
                      <span class="st-dist-name">
                        <span class="st-dist-dot" :class="viaColorClass(item.name)" aria-hidden="true" />
                        <span>{{ viaLabel(item.name) }}</span>
                      </span>
                      <span class="mono st-dist-meta">
                        {{ t("{count} 次", { count: item.count }) }} · {{ percentOf(item.count, viaTotal) }}%
                      </span>
                    </div>
                    <div class="st-dist-track">
                      <div
                        class="st-dist-fill"
                        :class="viaColorClass(item.name)"
                        :style="{ width: `${Math.max(4, percentOf(item.count, viaTotal))}%` }"
                      />
                    </div>
                  </div>
                </div>
                <p v-else class="st-dist-empty">{{ t("暂无记录") }}</p>
              </div>

              <div class="st-dist-divider" />

              <div class="st-dist-group">
                <p class="st-dist-heading">{{ t("输出格式") }}</p>
                <div v-if="stats.byFormat.length > 0" class="st-dist-list">
                  <div v-for="(item, idx) in stats.byFormat" :key="item.name" class="st-dist-row">
                    <div class="st-dist-row-head">
                      <span class="st-dist-name">
                        <span class="st-dist-dot" :class="formatColorClass(item.name, idx)" aria-hidden="true" />
                        <span class="mono">{{ formatDisplayName(item.name) }}</span>
                      </span>
                      <span class="mono st-dist-meta">
                        {{ t("{count} 次", { count: item.count }) }} · {{ percentOf(item.count, formatTotal) }}%
                      </span>
                    </div>
                    <div class="st-dist-track">
                      <div
                        class="st-dist-fill"
                        :class="formatColorClass(item.name, idx)"
                        :style="{ width: `${Math.max(4, percentOf(item.count, formatTotal))}%` }"
                      />
                    </div>
                  </div>
                </div>
                <p v-else class="st-dist-empty">{{ t("暂无记录") }}</p>
              </div>
            </div>
          </div>
        </section>
      </div>

      <!-- Tab 2: Access Logs -->
      <div v-else class="space-y-3">
        <div class="flex flex-wrap items-center gap-2">
          <form class="min-w-[180px] flex-1" @submit.prevent="applyLogSearch">
            <el-input
              v-model="logsSearch"
              clearable
              :placeholder="t('搜索 IP、客户端或规则')"
              :aria-label="t('搜索订阅日志')"
              @clear="applyLogSearch"
            >
              <template #prefix>
                <Search class="h-3.5 w-3.5 text-ink-3" />
              </template>
            </el-input>
          </form>
          <div class="w-[132px] shrink-0">
            <UiSelect v-model="logsVia" :options="viaOptions" :aria-label="t('筛选访问方式')" />
          </div>
          <UiButton
            variant="danger-quiet"
            size="sm"
            :disabled="logsData.total === 0 || clearingLogs"
            @click="clearLogsOpen = true"
          >
            <Trash2 class="h-3.5 w-3.5" />
            {{ t("清空日志") }}
          </UiButton>
        </div>

        <p v-if="logsError" class="rounded-field bg-danger-soft px-3 py-2 text-xs text-danger">{{ logsError }}</p>

        <div v-else-if="logsLoading && logsData.items.length === 0" class="st-agg-loading-box">
          <RefreshCw class="h-4 w-4 animate-spin text-ink-3" />
          <span>{{ t("正在加载日志...") }}</span>
        </div>

        <EmptyState
          v-else-if="!logsLoading && logsData.items.length === 0"
          :icon="Search"
          :title="t('暂无订阅日志')"
          :description="t('客户端通过直链、短链或规则转换拉取订阅后，会在此记录具体时间与来源。')"
        />

        <template v-else>
          <!-- Desktop table -->
          <div class="st-agg-logs-table-wrap hidden sm:block">
            <table class="st-table w-full">
              <thead>
                <tr>
                  <th class="w-40">{{ t("订阅时间") }}</th>
                  <th class="w-32">{{ t("访问方式") }}</th>
                  <th class="w-24">{{ t("格式") }}</th>
                  <th class="w-32">{{ t("客户端 IP") }}</th>
                  <th>{{ t("客户端 (User-Agent)") }}</th>
                  <th class="w-20 text-right">{{ t("节点") }}</th>
                </tr>
              </thead>
              <tbody>
                <tr v-for="row in logsData.items" :key="logRowKey(row)" class="st-table__row">
                  <td class="mono whitespace-nowrap text-[11.5px] text-ink">{{ formatFullTime(row.ts) }}</td>
                  <td class="whitespace-nowrap">
                    <div class="flex items-center gap-1">
                      <el-tag class="st-pill st-pill--compact" :class="viaPillClass(row.via)">
                        {{ viaLabel(row.via) }}
                      </el-tag>
                      <span v-if="row.shortCode" class="mono text-[10.5px] text-ink-3">/d/{{ row.shortCode }}</span>
                    </div>
                  </td>
                  <td>
                    <el-tag class="st-pill st-pill--compact mono uppercase">{{ row.format || "auto" }}</el-tag>
                  </td>
                  <td class="text-[11.5px] text-ink-2">
                    <span class="mono block truncate" :title="row.clientIp">{{ row.clientIp || "—" }}</span>
                    <span
                      v-if="ipGeoText(row.clientIp)"
                      class="block truncate text-[10.5px] text-ink-3"
                      :title="ipGeoText(row.clientIp)"
                    >
                      {{ ipGeoText(row.clientIp) }}
                    </span>
                  </td>
                  <td class="max-w-[260px] truncate text-[11.5px] text-ink-2" :title="row.userAgent">
                    {{ row.userAgent || "—" }}
                  </td>
                  <td class="mono text-right text-[11.5px] text-ink-2">{{ row.nodeCount }}</td>
                </tr>
              </tbody>
            </table>
          </div>

          <!-- Mobile borderless divider list -->
          <div class="st-agg-logs-mobile sm:hidden">
            <div v-for="row in logsData.items" :key="logRowKey(row)" class="st-agg-logs-mobile-row">
              <div class="flex flex-wrap items-center justify-between gap-1.5">
                <span class="mono text-xs font-medium text-ink">{{ formatFullTime(row.ts) }}</span>
                <div class="flex items-center gap-1">
                  <el-tag class="st-pill st-pill--compact" :class="viaPillClass(row.via)">{{ viaLabel(row.via) }}</el-tag>
                  <el-tag class="st-pill st-pill--compact mono uppercase">{{ row.format || "auto" }}</el-tag>
                </div>
              </div>
              <p class="mt-1 break-all text-[11.5px] text-ink-2">
                <span class="mono">{{ row.clientIp || "—" }}</span>
                <span v-if="ipGeoText(row.clientIp)" class="text-ink-3"> · {{ ipGeoText(row.clientIp) }}</span>
                <span v-if="row.shortCode" class="mono text-ink-3"> · /d/{{ row.shortCode }}</span>
                <span class="text-ink-3"> · {{ t("{count} 节点", { count: row.nodeCount }) }}</span>
              </p>
              <p v-if="row.userAgent" class="mt-0.5 break-all text-[11px] text-ink-3">{{ row.userAgent }}</p>
            </div>
          </div>

          <UiPagination
            v-model:page="logsPage"
            v-model:page-size="logsPageSize"
            :total="logsData.total"
            :unit="t('条记录')"
          />
        </template>
      </div>
    </div>

    <template #footer>
      <UiButton variant="quiet" size="sm" @click="emit('update:open', false)">{{ t("关闭") }}</UiButton>
    </template>
  </UiDialog>

  <ConfirmDialog
    :open="pendingDeleteLink !== null"
    :title="t('撤销短链')"
    :message="pendingDeleteLink ? t('确认撤销短链 /d/{code} 吗？撤销后该链接立即失效且无法恢复。', { code: pendingDeleteLink.code }) : ''"
    :confirm-label="t('撤销短链')"
    :loading="deletingLink"
    @update:open="(val) => !val && (pendingDeleteLink = null)"
    @confirm="confirmDeleteShortLink"
  />

  <ConfirmDialog
    :open="clearShortLinksOpen"
    :title="t('撤销全部短链')"
    :message="profile ? t('确认撤销「{name}」名下的全部 {count} 个短链吗？撤销后均立即失效。', { name: profile.name, count: stats?.totalShortLinkCount ?? 0 }) : ''"
    :confirm-label="t('全部撤销')"
    :loading="clearingShortLinks"
    @update:open="(val) => !val && (clearShortLinksOpen = false)"
    @confirm="confirmClearShortLinks"
  />

  <ConfirmDialog
    :open="resetTokenOpen"
    :title="t('重置并作废旧地址')"
    :message="profile ? t('重置后「{name}」的旧匿名订阅链接会立即失效，客户端需更换新链接。', { name: profile.name }) : ''"
    :confirm-label="t('确认重置')"
    :loading="resettingToken"
    @update:open="(val) => !val && (resetTokenOpen = false)"
    @confirm="confirmResetToken"
  />

  <ConfirmDialog
    :open="clearLogsOpen"
    :title="t('清空订阅日志')"
    :message="profile ? t('确认清空「{name}」的所有订阅日志吗？累计拉取计数不会重置。', { name: profile.name }) : ''"
    :confirm-label="t('清空日志')"
    :loading="clearingLogs"
    @update:open="(val) => !val && (clearLogsOpen = false)"
    @confirm="confirmClearLogs"
  />
</template>

<style scoped>
.st-agg-stats-dialog {
  display: flex;
  flex-direction: column;
  gap: 12px;
  min-width: 0;
}
.st-agg-stats-kpis {
  display: grid;
  grid-template-columns: repeat(4, minmax(0, 1fr));
  border: 1px solid var(--st-line);
  border-radius: 12px;
  background: var(--st-bg-soft);
  overflow: hidden;
}
.st-agg-stats-kpi {
  display: flex;
  flex-direction: column;
  gap: 3px;
  min-width: 0;
  padding: 12px 14px;
  border-right: 1px solid var(--st-line);
}
.st-agg-stats-kpi:last-child {
  border-right: 0;
}
.st-agg-stats-kpi-label {
  color: var(--st-ink-3);
  font-size: 11.5px;
}
.st-agg-stats-panel {
  padding: 13px 15px;
  border: 1px solid var(--st-line);
  border-radius: 12px;
  background: var(--st-bg);
}
.st-agg-stats-panel-head {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  margin-bottom: 10px;
}
.st-agg-stats-link-row {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 7px 8px 7px 11px;
  border: 1px solid var(--st-line);
  border-radius: 9px;
  background: var(--st-bg-soft);
}
.st-agg-loading-box {
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 8px;
  min-height: 110px;
  border: 1px dashed var(--st-line);
  border-radius: 10px;
  color: var(--st-ink-3);
  font-size: 12.5px;
}
.st-agg-short-list {
  display: flex;
  flex-direction: column;
}
.st-agg-short-row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding: 10px 0;
  border-bottom: 1px solid var(--st-line);
}
.st-agg-short-row:first-child {
  padding-top: 2px;
}
.st-agg-short-row:last-child {
  padding-bottom: 2px;
  border-bottom: 0;
}
/* 7-day vertical bar chart with explicit track height */
.st-agg-trend {
  display: grid;
  grid-template-columns: repeat(7, minmax(0, 1fr));
  gap: 8px;
  padding-top: 4px;
}
.st-agg-trend-col {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 5px;
  min-width: 0;
}
.st-agg-trend-val {
  min-height: 14px;
  color: var(--st-ink-2);
  font-size: 10.5px;
  line-height: 1;
}
.st-agg-trend-track {
  position: relative;
  width: 100%;
  max-width: 28px;
  height: 84px;
  border-radius: 6px;
  background: var(--st-bg-soft);
  overflow: hidden;
}
.st-agg-trend-bar {
  position: absolute;
  right: 0;
  bottom: 0;
  left: 0;
  border-radius: 6px;
  background: linear-gradient(180deg, var(--st-brand), var(--st-violet));
  transition: height 240ms var(--st-ease);
}
.st-agg-trend-date {
  color: var(--st-ink-3);
  font-size: 10.5px;
  line-height: 1;
}
/* Horizontal proportion breakdown */
.st-dist-sections {
  display: flex;
  flex-direction: column;
  gap: 12px;
}
.st-dist-group {
  display: flex;
  flex-direction: column;
  gap: 8px;
}
.st-dist-heading {
  margin: 0;
  color: var(--st-ink-3);
  font-size: 11.5px;
  font-weight: 600;
}
.st-dist-divider {
  height: 1px;
  background: var(--st-line);
}
.st-dist-list {
  display: flex;
  flex-direction: column;
  gap: 8px;
}
.st-dist-row {
  display: flex;
  flex-direction: column;
  gap: 4px;
}
.st-dist-row-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  font-size: 12px;
}
.st-dist-name {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
  color: var(--st-ink);
  font-weight: 500;
}
.st-dist-dot {
  flex: none;
  width: 7px;
  height: 7px;
  border-radius: 999px;
  background: var(--st-ink-3);
}
.st-dist-dot.is-brand { background: var(--st-brand); }
.st-dist-dot.is-ok { background: var(--st-ok); }
.st-dist-dot.is-violet { background: var(--st-violet); }
.st-dist-dot.is-cyan { background: var(--st-cyan); }
.st-dist-dot.is-warn { background: var(--st-warn); }
.st-dist-meta {
  flex: none;
  color: var(--st-ink-3);
  font-size: 11px;
}
.st-dist-track {
  height: 6px;
  border-radius: 999px;
  background: var(--st-bg-sink);
  overflow: hidden;
}
.st-dist-fill {
  height: 100%;
  border-radius: inherit;
  background: var(--st-ink-3);
  transition: width 260ms var(--st-ease);
}
.st-dist-fill.is-brand { background: var(--st-brand); }
.st-dist-fill.is-ok { background: var(--st-ok); }
.st-dist-fill.is-violet { background: var(--st-violet); }
.st-dist-fill.is-cyan { background: var(--st-cyan); }
.st-dist-fill.is-warn { background: var(--st-warn); }
.st-dist-empty {
  margin: 0;
  padding: 8px 10px;
  border: 1px dashed var(--st-line);
  border-radius: 8px;
  color: var(--st-ink-3);
  font-size: 11.5px;
  text-align: center;
}
.st-agg-logs-table-wrap {
  max-height: 360px;
  overflow: auto;
  border: 1px solid var(--st-line);
  border-radius: 10px;
}
.st-agg-logs-table-wrap thead th {
  position: sticky;
  top: 0;
  z-index: 1;
  background: var(--st-bg-soft);
}
.st-agg-logs-mobile {
  display: flex;
  flex-direction: column;
}
.st-agg-logs-mobile-row {
  padding: 10px 2px;
  border-bottom: 1px solid var(--st-line);
}
.st-agg-logs-mobile-row:last-child {
  border-bottom: 0;
}
@media (max-width: 767px) {
  .st-agg-stats-kpis {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }
  .st-agg-stats-kpi {
    border-right: 0;
    border-bottom: 1px solid var(--st-line);
  }
  .st-agg-stats-kpi:nth-child(odd) {
    border-right: 1px solid var(--st-line);
  }
  .st-agg-stats-kpi:nth-last-child(-n + 2) {
    border-bottom: 0;
  }
}
@media (max-width: 639px) {
  .st-agg-stats-link-row {
    flex-direction: column;
    align-items: stretch;
  }
}
</style>
