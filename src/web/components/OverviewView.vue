<script setup lang="ts">
import { localeTag, t } from "@shared/i18n";
import type { BackendListResponse, BackendView, DashboardStats } from "@shared/types";
import { Activity, Gauge, Globe, Lock, RefreshCw, Server, ShieldBan, Users } from "lucide-vue-next";
import { computed, onBeforeUnmount, onMounted, watch } from "vue";
import { api } from "../api";
import { branding } from "../branding";
import {
  isMaskedUrl,
  STAR_STATUS_EVENT,
  URL_MASK_EVENT,
  useStarStatus,
} from "../composables/useStarStatus";
import { formatLatencyMs, formatTimeWindow, routingStrategyLabel } from "../format";
import { ensureIpGeo, ipGeoText } from "../ipGeo";
import TimelineChart from "./TimelineChart.vue";
import UiButton from "./ui/UiButton.vue";
import UiSelect from "./ui/UiSelect.vue";

const props = defineProps<{
  stats: DashboardStats | null;
  pool: BackendListResponse | null;
  loading: boolean;
  hours?: number;
}>();

const emit = defineEmits<{
  refresh: [];
  changeHours: [hours: number];
  jumpToLogs: [filter: { ip?: string; domain?: string; subId?: string; target?: string }];
  quickBan: [payload: { type: "ip" | "domain" | "sub_id"; pattern: string; reason: string }];
  notify: [msg: string, tone?: "ok" | "err"];
  manageBackends: [];
  manageConverters: [];
}>();

const { isStarVerified, requestOpenStarVerify } = useStarStatus();

function handleMaskRefresh() {
  emit("refresh");
}

function unlockFromOverview() {
  requestOpenStarVerify(() => {
    void api
      .setSubscriptionUrlMask(false)
      .then(() => {
        emit("notify", t("已关闭订阅地址脱敏，现在可查看完整地址"), "ok");
        emit("refresh");
      })
      .catch(() => {});
  });
}

function handleRankClick(group: { key: string; filter: (value: string) => { ip?: string; domain?: string; subId?: string; target?: string } }, value: string) {
  if (group.key === "subids" && isMaskedUrl(value)) {
    emit("jumpToLogs", {});
    return;
  }
  emit("jumpToLogs", group.filter(value));
}

onMounted(() => {
  window.addEventListener(STAR_STATUS_EVENT, handleMaskRefresh);
  window.addEventListener(URL_MASK_EVENT, handleMaskRefresh);
});

onBeforeUnmount(() => {
  window.removeEventListener(STAR_STATUS_EVENT, handleMaskRefresh);
  window.removeEventListener(URL_MASK_EVENT, handleMaskRefresh);
});

watch(
  () => (props.stats?.topIps ?? []).map((item) => item.value).join(","),
  () => {
    const ips = (props.stats?.topIps ?? []).map((item) => item.value);
    if (ips.length > 0) void ensureIpGeo(ips);
  },
  { immediate: true },
);

const OVERVIEW_RANGE_OPTIONS = computed(() => [
  { value: "24", label: t("近 24 小时") },
  { value: "168", label: t("近 7 天") },
]);
const hoursValue = computed({
  get: () => String(props.hours ?? 24),
  set: (value: string) => emit("changeHours", Number(value)),
});

const poolBackends = computed(() => props.pool?.items ?? []);
const poolStrategy = computed(() => routingStrategyLabel(props.pool?.routing.strategy));
const rangeLabel = computed(() => formatTimeWindow(props.stats?.windowHours ?? props.hours ?? 24));

function backendState(b: BackendView): { label: string; className: string } {
  if (!b.enabled) return { label: t("已停用"), className: "" };
  if (b.drain) return { label: t("已暂停接新请求"), className: "st-pill--warn" };
  if (b.circuit === "open") return { label: t("已自动暂停"), className: "st-pill--danger" };
  if (b.circuit === "half_open") return { label: t("正在尝试恢复"), className: "st-pill--warn" };
  if (!b.online) return { label: t("离线"), className: "st-pill--danger" };
  return { label: t("在线"), className: "st-pill--ok" };
}

const cards = computed(() => {
  const s = props.stats;
  return [
    {
      label: t("今日请求"),
      icon: Activity,
      tone: "blue",
      value: s ? s.todayRequests.toLocaleString() : "—",
      sub: s
        ? t("{range} · 共 {total} 次 · 缓存命中 {cacheHits} 次", {
            range: rangeLabel.value,
            total: s.totalRequests.toLocaleString(localeTag()),
            cacheHits: s.cacheHits.toLocaleString(localeTag()),
          })
        : t("等待数据"),
    },
    {
      label: t("已拦截"),
      icon: ShieldBan,
      tone: "rose",
      value: s ? (s.blockedRequests + s.ratelimitedRequests).toLocaleString() : "—",
      sub: s
        ? t("黑名单 {blocked} · 限流 {limited}", {
            blocked: s.blockedRequests.toLocaleString(localeTag()),
            limited: s.ratelimitedRequests.toLocaleString(localeTag()),
          })
        : t("等待数据"),
    },
    {
      label: t("活跃 IP"),
      icon: Users,
      tone: "cyan",
      value: s ? s.uniqueIps.toLocaleString() : "—",
      sub: s ? t("{range} · 独立客户端", { range: rangeLabel.value }) : t("等待数据"),
    },
    {
      label: t("平均耗时"),
      icon: Gauge,
      tone: "amber",
      value: s ? `${s.avgLatencyMs} ms` : "—",
      sub: s
        ? t("后端异常 {errors} 次 · 自动切换 {failovers} 次", {
            errors: s.errorRequests.toLocaleString(localeTag()),
            failovers: s.failoverRequests.toLocaleString(localeTag()),
          })
        : t("等待数据"),
    },
  ];
});

const rankingGroups = computed(() => {
  const s = props.stats;
  return [
    {
      key: "ips",
      title: t("高频客户端 IP"),
      icon: Users,
      tone: "cyan",
      empty: t("暂无客户端访问记录"),
      items: (s?.topIps ?? []).slice(0, 5),
      banType: "ip" as const,
      banReason: `${t("来自概览：高频客户端 IP")} · ${rangeLabel.value}`,
      banTitle: t("将该客户端 IP 加入黑名单"),
      filter: (value: string) => ({ ip: value }),
    },
    {
      key: "subids",
      title: t("高频订阅 ID"),
      icon: Activity,
      tone: "violet",
      empty: t("暂无识别到的订阅 ID"),
      items: (s?.topSubIds ?? []).slice(0, 5),
      banType: "sub_id" as const,
      banReason: `${t("来自概览：高频订阅 ID")} · ${rangeLabel.value}`,
      banTitle: t("将该订阅 ID 加入黑名单"),
      filter: (value: string) => ({ subId: value }),
    },
    {
      key: "domains",
      title: t("高频订阅域名"),
      icon: Globe,
      tone: "amber",
      empty: t("暂无订阅域名"),
      items: (s?.topDomains ?? []).slice(0, 5),
      banType: "domain" as const,
      banReason: `${t("来自概览：高频域名")} · ${rangeLabel.value}`,
      banTitle: t("将该域名加入黑名单"),
      filter: (value: string) => ({ domain: value }),
    },
  ];
});

</script>

<template>
  <div class="st-page st-overview st-page--fill">
    <section class="st-metric-grid" :aria-label="t('运行概览指标')">
      <article
        v-for="card in cards"
        :key="card.label"
        class="st-card st-metric-card"
        :class="`st-metric-card--${card.tone}`"
      >
        <div class="st-metric-head">
          <span class="st-metric-icon">
            <component :is="card.icon" class="h-4 w-4" />
          </span>
          <span class="st-metric-label">{{ card.label }}</span>
        </div>
        <p class="st-metric-value">{{ card.value }}</p>
        <p class="st-metric-meta" :title="card.sub">{{ card.sub }}</p>
      </article>
    </section>

    <div class="st-overview-grid">
      <section class="st-card st-overview-card st-overview-trend st-zone-card st-zone-card--blue">
        <header class="st-card-head">
          <div class="st-card-head-main">
            <span class="st-head-icon st-head-icon--blue"><Activity class="h-3.5 w-3.5" /></span>
            <h2 class="st-card-title">{{ t("请求与拦截趋势") }}</h2>
          </div>
          <div class="st-card-head-actions">
            <div class="w-[140px] shrink-0">
              <UiSelect v-model="hoursValue" :options="OVERVIEW_RANGE_OPTIONS" :aria-label="t('概览统计时间范围')" />
            </div>
            <div class="st-chart-legend">
              <span><i style="background: var(--st-chart-1)" />{{ t("放行") }}</span>
              <span><i style="background: var(--st-danger)" />{{ t("拦截") }}</span>
              <span><i style="background: var(--st-warn)" />{{ t("异常") }}</span>
            </div>
            <UiButton
              variant="quiet"
              size="sm"
              :title="t('刷新数据')"
              :aria-label="t('刷新数据')"
              :disabled="loading"
              @click="emit('refresh')"
            >
              <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': loading }" />
              <span>{{ t("刷新") }}</span>
            </UiButton>
          </div>
        </header>
        <div v-if="stats" class="st-overview-chart">
          <TimelineChart :data="stats.timeline" />
        </div>
        <div v-else class="flex min-h-[260px] flex-1 items-center justify-center">
          <el-skeleton :rows="4" animated class="w-full" />
        </div>
      </section>

      <section class="st-card st-overview-card st-overview-backend st-zone-card st-zone-card--teal">
        <header class="st-card-head">
          <div class="st-card-head-main">
            <span class="st-head-icon st-head-icon--teal"><Server class="h-3.5 w-3.5" /></span>
            <div class="min-w-0">
              <h2 class="st-card-title">{{ t("后端池") }}</h2>
              <p class="st-card-meta">{{ t("{strategy} · 最多尝试 {count} 次", { strategy: poolStrategy, count: pool?.routing.maxAttempts ?? 2 }) }}</p>
            </div>
          </div>
          <div class="st-card-head-actions">
            <el-tag
              class="st-pill st-pill--dot"
              :class="
                !pool || pool.summary.enabled === 0
                  ? ''
                  : pool.summary.healthy > 0
                    ? 'st-pill--ok'
                    : 'st-pill--danger'
              "
            >
              {{
                !pool
                  ? t("检测中")
                  : pool.summary.enabled === 0
                    ? t("未启用")
                    : t("{healthy}/{enabled} 在线", { healthy: pool.summary.healthy, enabled: pool.summary.enabled })
              }}
            </el-tag>
            <el-button link class="st-link-btn" @click="emit('manageBackends')">{{ t("管理") }}</el-button>
          </div>
        </header>

        <div class="st-backend-list">
          <div v-for="b in poolBackends" :key="b.id" class="st-backend-row">
            <span class="st-backend-avatar"><Server class="h-3.5 w-3.5" /></span>
            <div class="min-w-0 flex-1">
              <div class="flex flex-wrap items-center gap-1.5">
                <span class="st-backend-name">{{ b.name }}</span>
                <el-tag class="st-pill" :class="backendState(b).className">
                  {{ backendState(b).label }}
                </el-tag>
              </div>
              <div class="st-backend-url mono" :title="b.url">{{ b.url }}</div>
            </div>
            <div class="st-backend-metrics">
              <span class="mono text-ink-2">
                {{ formatLatencyMs(b.ewmaLatencyMs ?? b.probeLatencyMs) }}
              </span>
              <span>{{ t("权重 {weight}", { weight: b.weight }) }}</span>
            </div>
          </div>
          <el-empty
            v-if="poolBackends.length === 0"
            :image-size="34"
            :description="t('尚未配置后端')"
            class="st-empty-inline"
          >
            <template #image>
              <el-icon class="st-empty-icon"><Server /></el-icon>
            </template>
          </el-empty>
        </div>
      </section>
    </div>

    <section v-if="stats && stats.totalRequests === 0" class="st-flat-section" :aria-label="t('快速开始')">
      <div class="st-card-head-main">
        <span class="st-head-icon st-head-icon--blue"><Activity class="h-3.5 w-3.5" /></span>
        <h2 class="st-card-title">{{ t("开始使用 {name}", { name: branding.name }) }}</h2>
        <el-tag class="st-pill">{{ t("3 步完成") }}</el-tag>
      </div>
      <div class="grid grid-cols-1 gap-2.5 md:grid-cols-3">
        <div class="rounded-card border border-line bg-surface p-3">
          <div class="flex items-center gap-2">
            <el-tag class="st-pill pill-index mono">1</el-tag>
            <p class="text-xs font-medium text-ink">{{ t("配置转换入口") }}</p>
          </div>
          <p class="mt-1.5 text-[11px] leading-relaxed text-ink-3">
            {{ t("客户端使用公网地址的") }} <code class="st-code">/sub</code> {{ t("作为订阅入口，通过") }} <code class="st-code">target</code> {{ t("指定目标格式，并通过") }} <code class="st-code">url</code> {{ t("传入原始订阅链接。") }}
          </p>
        </div>
        <div class="rounded-card border border-line bg-surface p-3">
          <div class="flex items-center gap-2">
            <el-tag class="st-pill pill-index mono">2</el-tag>
            <p class="text-xs font-medium text-ink">{{ t("准备转换后端") }}</p>
          </div>
          <p class="mt-1.5 text-[11px] leading-relaxed text-ink-3">
            {{ t("关联已部署的转换器，或安装内置 subconverter 实例。") }}
          </p>
          <div class="mt-2 flex flex-wrap gap-1.5">
            <UiButton size="sm" variant="quiet" class="h-7 px-2.5" @click="emit('manageBackends')">{{ t("前往后端") }}</UiButton>
            <UiButton size="sm" variant="quiet" class="h-7 px-2.5" @click="emit('manageConverters')">{{ t("安装转换器") }}</UiButton>
          </div>
        </div>
        <div class="rounded-card border border-line bg-surface p-3">
          <div class="flex items-center gap-2">
            <el-tag class="st-pill pill-index mono">3</el-tag>
            <p class="text-xs font-medium text-ink">{{ t("查看日志与防护") }}</p>
          </div>
          <p class="mt-1.5 text-[11px] leading-relaxed text-ink-3">
            {{ t("有请求后就可以查看请求日志和订阅统计，也可以按需配置黑名单和限流。") }}
          </p>
          <div class="mt-2">
            <UiButton size="sm" variant="quiet" class="h-7 px-2.5" @click="emit('jumpToLogs', {})">{{ t("打开请求日志") }}</UiButton>
          </div>
        </div>
      </div>
    </section>

    <section v-else class="st-ranking-grid" :aria-label="t('高频排行')">
      <div
        v-for="group in rankingGroups"
        :key="group.key"
        class="st-card st-ranking-card st-zone-card"
        :class="`st-zone-card--${group.tone}`"
      >
        <header class="st-card-head">
          <div class="st-card-head-main">
            <span class="st-head-icon" :class="`st-head-icon--${group.tone}`">
              <component :is="group.icon" class="h-3.5 w-3.5" />
            </span>
            <h2 class="st-card-title">{{ group.title }}</h2>
          </div>
          <span class="st-card-meta">{{ t("前 5") }}</span>
        </header>

        <div v-if="group.items.length > 0" class="st-rank-list">
          <div
            v-for="(item, idx) in group.items"
            :key="item.value"
            class="st-rank-row group"
            :class="{ 'st-rank-row--geo': group.key === 'ips' }"
          >
            <el-button
              text
              class="st-rank-main"
              :title="group.key === 'subids' && isMaskedUrl(item.value) ? t('订阅 ID 已脱敏，验证 Star 后可按 ID 筛选') : t('查看 {value} 的请求日志', { value: item.value })"
              @click="handleRankClick(group, item.value)"
            >
              <span class="st-rank-index mono">{{ String(idx + 1).padStart(2, "0") }}</span>
              <span class="min-w-0 flex-1">
                <span class="mono st-rank-value">{{ item.value }}</span>
                <span
                  v-if="group.key === 'ips' && ipGeoText(item.value)"
                  class="mt-0.5 block truncate text-[11px] leading-tight text-ink-3"
                  :title="ipGeoText(item.value)"
                >
                  {{ ipGeoText(item.value) }}
                </span>
              </span>
              <span class="mono st-rank-num">{{ item.count }}</span>
            </el-button>
            <UiButton
              v-if="!(group.key === 'subids' && isMaskedUrl(item.value))"
              variant="danger-quiet"
              size="sm"
              class="!h-7 !px-2 shrink-0"
              :title="group.banTitle"
              :aria-label="group.banTitle"
              @click="emit('quickBan', { type: group.banType, pattern: item.value, reason: group.banReason })"
            >
              <ShieldBan class="h-3.5 w-3.5" />
              <span>{{ t("拉黑") }}</span>
            </UiButton>
            <UiButton
              v-else-if="!isStarVerified"
              variant="quiet"
              size="sm"
              class="!h-7 !px-2 shrink-0"
              :title="t('验证 Star 解锁')"
              :aria-label="t('验证 Star 解锁')"
              @click="unlockFromOverview"
            >
              <Lock class="h-3.5 w-3.5" />
              <span>{{ t("解锁") }}</span>
            </UiButton>
          </div>
        </div>
        <el-empty v-else :image-size="34" :description="group.empty" class="st-empty-inline">
          <template #image>
            <el-icon class="st-empty-icon"><component :is="group.icon" /></el-icon>
          </template>
        </el-empty>
      </div>
    </section>
  </div>
</template>
