<script setup lang="ts">
import type { BackendAction, BackendListResponse, BackendView, DashboardStats } from "@shared/types";
import {
  Activity,
  Gauge,
  Globe,
  RefreshCw,
  ScrollText,
  Server,
  Settings,
  ShieldBan,
  Users,
} from "lucide-vue-next";
import { computed, ref } from "vue";
import { api } from "../api";
import TimelineChart from "./TimelineChart.vue";

const props = defineProps<{
  stats: DashboardStats | null;
  pool: BackendListResponse | null;
  loading: boolean;
}>();

const emit = defineEmits<{
  refresh: [];
  jumpToLogs: [filter: { ip?: string; domain?: string; subId?: string; target?: string }];
  quickBan: [payload: { type: "ip" | "domain" | "sub_id"; pattern: string; reason: string }];
  notify: [msg: string, tone?: "ok" | "err"];
  manageBackends: [];
  navigate: [tab: "logs" | "blacklist" | "subscriptions" | "backends" | "settings"];
}>();

const runningAction = ref<BackendAction | null>(null);

const poolBackends = computed(() => props.pool?.items ?? []);
const poolStrategy = computed(() => {
  const labels: Record<string, string> = {
    weighted_rr: "按权重轮流",
    least_latency: "优先最快节点",
    sticky: "固定节点",
  };
  return labels[props.pool?.routing.strategy ?? "weighted_rr"] ?? "按权重轮流";
});

function backendStateLabel(b: BackendView): string {
  if (!b.enabled) return "已停用";
  if (b.drain) return "暂停接新请求";
  if (b.circuit === "open") return "已自动暂停";
  if (b.circuit === "half_open") return "正在尝试恢复";
  if (!b.online) return "离线";
  return "在线";
}

const cards = computed(() => {
  const s = props.stats;
  return [
    {
      label: "今日请求",
      value: s ? s.todayRequests.toLocaleString() : "—",
      sub: s
        ? `近 ${s.windowHours} 小时 ${s.totalRequests.toLocaleString()} 次 · 缓存 ${s.cacheHits} 次`
        : "等待数据",
    },
    {
      label: "已拦截",
      value: s ? (s.blockedRequests + s.ratelimitedRequests).toLocaleString() : "—",
      sub: s ? `黑名单 ${s.blockedRequests} · 频率限制 ${s.ratelimitedRequests}` : "等待数据",
    },
    {
      label: "活跃 IP",
      value: s ? s.uniqueIps.toLocaleString() : "—",
      sub: s ? `黑名单规则 ${s.activeBlacklistRules} 条生效` : "等待数据",
    },
    {
      label: "平均耗时",
      value: s ? `${s.avgLatencyMs} ms` : "—",
      sub: s ? `后端异常 ${s.errorRequests} · 自动切换 ${s.failoverRequests}` : "等待数据",
    },
  ];
});

const quickLinks = [
  { key: "logs" as const, label: "请求日志", icon: ScrollText },
  { key: "blacklist" as const, label: "黑名单", icon: ShieldBan },
  { key: "subscriptions" as const, label: "订阅统计", icon: Gauge },
  { key: "backends" as const, label: "后端节点", icon: Server },
  { key: "settings" as const, label: "系统设置", icon: Settings },
];

const rankingGroups = computed(() => {
  const s = props.stats;
  return [
    {
      key: "ips",
      title: "高频客户端 IP",
      icon: Users,
      empty: "暂无客户端访问记录",
      items: (s?.topIps ?? []).slice(0, 5),
      banType: "ip" as const,
      banReason: "来自概览：高频客户端 IP",
      filter: (value: string) => ({ ip: value }),
    },
    {
      key: "subids",
      title: "高频订阅 ID",
      icon: Activity,
      empty: "暂无识别到的订阅 ID",
      items: (s?.topSubIds ?? []).slice(0, 5),
      banType: "sub_id" as const,
      banReason: "来自概览：高频订阅 ID",
      filter: (value: string) => ({ subId: value }),
    },
    {
      key: "domains",
      title: "高频订阅域名",
      icon: Globe,
      empty: "暂无订阅域名",
      items: (s?.topDomains ?? []).slice(0, 5),
      banType: "domain" as const,
      banReason: "来自概览：高频域名",
      filter: (value: string) => ({ domain: value }),
    },
  ];
});

async function runBackendAction(action: BackendAction, label: string) {
  if (runningAction.value !== null) return;
  runningAction.value = action;
  try {
    const res = await api.backendActionAll(action);
    const okCount = res.results.filter((r) => r.ok).length;
    const failed = res.results.length - okCount;
    if (res.ok) {
      emit("notify", `${label}成功（${okCount}/${res.results.length} 个节点）`, "ok");
    } else {
      emit("notify", `${label}完成：${okCount} 成功，${failed} 失败`, "err");
    }
    emit("refresh");
  } catch (err) {
    emit("notify", `${label}出错：${err instanceof Error ? err.message : "未知错误"}`, "err");
  } finally {
    runningAction.value = null;
  }
}
</script>

<template>
  <div class="st-page">
    <div class="st-overview-top">
      <section class="st-card st-stats-card" aria-label="运行概览指标">
        <div class="st-stats-grid">
          <div v-for="card in cards" :key="card.label" class="st-stat-cell">
            <p class="st-stat-label">{{ card.label }}</p>
            <p class="st-stat-value">{{ card.value }}</p>
            <p class="st-stat-meta" :title="card.sub">{{ card.sub }}</p>
          </div>
        </div>
      </section>

      <section class="st-card st-quick-card" aria-labelledby="overview-quick-title">
        <header class="st-quick-head">
          <p id="overview-quick-title" class="st-quick-title">快捷入口</p>
        </header>
        <div class="st-quick-grid">
          <button type="button" class="st-quick-item" :disabled="loading" @click="emit('refresh')">
            <RefreshCw class="st-quick-ico h-4 w-4" :class="{ 'animate-spin': loading }" />
            刷新数据
          </button>
          <button
            v-for="link in quickLinks"
            :key="link.key"
            type="button"
            class="st-quick-item"
            @click="emit('navigate', link.key)"
          >
            <component :is="link.icon" class="st-quick-ico h-4 w-4" />
            {{ link.label }}
          </button>
        </div>
      </section>
    </div>

    <!-- Trend + backend status -->
    <div
      class="grid grid-cols-1 gap-3.5 xl:grid-cols-[minmax(0,2.25fr)_minmax(320px,1fr)]"
    >
      <div class="st-card min-w-0 p-5">
        <div class="mb-4 flex flex-wrap items-start justify-between gap-3">
          <div>
            <h3 class="font-display text-[0.95rem] font-semibold text-ink">请求与拦截趋势</h3>
            <p class="mt-0.5 text-xs text-ink-3">按小时统计，包含拦截、频率限制和后端异常</p>
          </div>
          <div class="flex items-center gap-3.5 text-[11px] text-ink-3">
            <span class="flex items-center gap-1.5">
              <span class="h-2 w-2 rounded-full" style="background: var(--st-chart-1)" />
              放行
            </span>
            <span class="flex items-center gap-1.5">
              <span class="h-2 w-2 rounded-full" style="background: var(--st-danger)" />
              拦截
            </span>
            <span class="flex items-center gap-1.5">
              <span class="h-2 w-2 rounded-full" style="background: var(--st-warn)" />
              异常
            </span>
          </div>
        </div>
        <TimelineChart v-if="stats" :data="stats.timeline" />
        <div v-else class="flex h-[220px] items-center justify-center">
          <span class="st-spinner" />
        </div>
      </div>

      <div class="st-card flex flex-col p-5">
        <div class="flex items-start justify-between gap-3">
          <div class="flex items-center gap-2.5">
            <div
              class="flex h-9 w-9 items-center justify-center rounded-xl border border-line bg-soft text-ink-2"
            >
              <Server class="h-4 w-4" />
            </div>
            <div>
              <h3 class="font-display text-[0.95rem] font-semibold text-ink">
                Subconverter 后端
              </h3>
              <p class="mt-0.5 text-[11px] text-ink-3">
                {{ poolStrategy }} · 最多尝试 {{ pool?.routing.maxAttempts ?? 2 }} 次
              </p>
            </div>
          </div>
          <span
            class="st-pill st-pill--dot shrink-0"
            :class="(pool?.summary.healthy ?? 0) > 0 ? 'st-pill--ok' : 'st-pill--danger'"
          >
            {{ pool?.summary.healthy ?? 0 }}/{{ pool?.summary.enabled ?? 0 }} 在线
          </span>
        </div>

        <div class="mt-4 mb-4 space-y-1.5">
          <div
            v-for="b in poolBackends"
            :key="b.id"
            class="flex items-center justify-between gap-2 rounded-field border border-line bg-soft px-3 py-2 text-xs"
          >
            <div class="min-w-0">
              <div class="flex items-center gap-2">
                <span class="truncate font-medium text-ink">{{ b.name }}</span>
                <span
                  class="st-pill h-5 px-2 text-[10px]"
                  :class="
                    !b.enabled
                      ? ''
                      : b.circuit !== 'closed'
                        ? 'st-pill--warn'
                        : b.online
                          ? 'st-pill--ok'
                          : 'st-pill--danger'
                  "
                >
                  {{ backendStateLabel(b) }}
                </span>
              </div>
              <div class="mono mt-0.5 truncate text-[10.5px] text-ink-3" :title="b.url">
                {{ b.url }}
              </div>
            </div>
            <div class="shrink-0 text-right">
              <div class="mono text-[11px] text-ink-2">
                {{
                  b.ewmaLatencyMs != null
                    ? b.ewmaLatencyMs + " ms"
                    : b.probeLatencyMs != null
                      ? b.probeLatencyMs + " ms"
                      : "—"
                }}
              </div>
              <div class="mt-0.5 text-[10px] text-ink-3">权重 {{ b.weight }}</div>
            </div>
          </div>
          <p v-if="poolBackends.length === 0" class="py-4 text-center text-xs text-ink-3">
            尚未配置后端节点
          </p>
        </div>

        <div class="mt-auto space-y-2 border-t border-line pt-4">
          <div class="grid grid-cols-3 gap-2">
            <button
              type="button"
              class="st-btn st-btn--quiet st-btn--sm h-8 px-2 text-[0.74rem]"
              :disabled="runningAction !== null"
              @click="runBackendAction('readconf', '重新加载配置')"
            >
              {{ runningAction === "readconf" ? "执行中" : "重新加载配置" }}
            </button>
            <button
              type="button"
              class="st-btn st-btn--quiet st-btn--sm h-8 px-2 text-[0.74rem]"
              :disabled="runningAction !== null"
              @click="runBackendAction('refreshrules', '刷新规则')"
            >
              {{ runningAction === "refreshrules" ? "执行中" : "刷新规则" }}
            </button>
            <button
              type="button"
              class="st-btn st-btn--quiet st-btn--sm h-8 px-2 text-[0.74rem]"
              :disabled="runningAction !== null"
              @click="runBackendAction('flushcache', '清除缓存')"
            >
              {{ runningAction === "flushcache" ? "执行中" : "清除缓存" }}
            </button>
          </div>
          <button
            type="button"
            class="st-btn st-btn--ghost st-btn--sm h-8 w-full text-[0.74rem]"
            @click="emit('manageBackends')"
          >
            管理后端节点 →
          </button>
        </div>
      </div>
    </div>

    <!-- Rankings -->
    <div class="grid grid-cols-1 gap-3.5 md:grid-cols-2 xl:grid-cols-3">
      <div v-for="group in rankingGroups" :key="group.key" class="st-card min-w-0 p-5">
        <div class="flex items-center justify-between gap-2">
          <div class="flex items-center gap-2">
            <component :is="group.icon" class="h-4 w-4 text-ink-3" />
            <h3 class="font-display text-[0.92rem] font-semibold text-ink">{{ group.title }}</h3>
          </div>
          <span class="st-pill">TOP 5</span>
        </div>

        <div v-if="group.items.length > 0" class="mt-3.5 space-y-0.5">
          <div v-for="(item, idx) in group.items" :key="item.value" class="group relative -mx-2">
            <button
              type="button"
              class="flex w-full items-center gap-2.5 rounded-lg px-2 py-2 text-left transition-colors hover:bg-soft focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-brand"
              :title="`查看 ${item.value} 的请求日志`"
              @click="emit('jumpToLogs', group.filter(item.value))"
            >
              <span class="mono w-5 shrink-0 text-[10px] text-ink-3">
                {{ String(idx + 1).padStart(2, "0") }}
              </span>
              <span
                class="mono min-w-0 flex-1 truncate text-xs text-ink transition-colors group-hover:text-brand-text"
              >
                {{ item.value }}
              </span>
              <span class="mono shrink-0 text-[11px] text-ink-3">{{ item.count }}</span>
              <span class="h-8 w-8 shrink-0" aria-hidden="true" />
            </button>
            <button
              type="button"
              class="st-icon-btn st-icon-btn--danger absolute top-1/2 right-2 h-8 w-8 -translate-y-1/2 opacity-0 transition-opacity group-hover:opacity-100 group-focus-within:opacity-100 focus-visible:opacity-100 max-lg:opacity-100"
              :title="`拉黑该${group.title.replace('高频', '').replace('客户端 ', '')}`"
              @click="emit('quickBan', { type: group.banType, pattern: item.value, reason: group.banReason })"
            >
              <ShieldBan class="h-3.5 w-3.5" />
            </button>
          </div>
        </div>
        <p v-else class="py-9 text-center text-xs text-ink-3">{{ group.empty }}</p>
      </div>
    </div>
  </div>
</template>
