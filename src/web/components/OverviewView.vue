<script setup lang="ts">
import type { BackendAction, BackendListResponse, BackendView, DashboardStats } from "@shared/types";
import { Activity, Gauge, Globe, RefreshCw, Server, ShieldBan, Users } from "lucide-vue-next";
import { computed, ref } from "vue";
import { api } from "../api";
import TimelineChart from "./TimelineChart.vue";
import UiButton from "./ui/UiButton.vue";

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
      icon: Activity,
      value: s ? s.todayRequests.toLocaleString() : "—",
      sub: s
        ? `近 ${s.windowHours} 小时 ${s.totalRequests.toLocaleString()} 次 · 缓存 ${s.cacheHits} 次`
        : "等待数据",
    },
    {
      label: "已拦截",
      icon: ShieldBan,
      value: s ? (s.blockedRequests + s.ratelimitedRequests).toLocaleString() : "—",
      sub: s ? `黑名单 ${s.blockedRequests} · 频率限制 ${s.ratelimitedRequests}` : "等待数据",
    },
    {
      label: "活跃 IP",
      icon: Users,
      value: s ? s.uniqueIps.toLocaleString() : "—",
      sub: s ? `黑名单规则 ${s.activeBlacklistRules} 条生效` : "等待数据",
    },
    {
      label: "平均耗时",
      icon: Gauge,
      value: s ? `${s.avgLatencyMs} ms` : "—",
      sub: s ? `后端异常 ${s.errorRequests} · 自动切换 ${s.failoverRequests}` : "等待数据",
    },
  ];
});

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
  <div class="st-page st-overview">
    <section class="st-metric-grid" aria-label="运行概览指标">
      <article v-for="card in cards" :key="card.label" class="st-card st-metric-card">
        <div class="st-metric-head">
          <span class="st-metric-label">{{ card.label }}</span>
          <span class="st-metric-icon">
            <component :is="card.icon" class="h-4 w-4" />
          </span>
        </div>
        <p class="st-metric-value">{{ card.value }}</p>
        <p class="st-metric-meta" :title="card.sub">{{ card.sub }}</p>
      </article>
    </section>

    <div class="st-overview-grid">
      <section class="st-card st-overview-card st-overview-trend">
        <header class="st-overview-card-head">
          <div>
            <h2 class="st-card-title">请求与拦截趋势</h2>
            <p class="st-card-desc">按小时统计，包含拦截、频率限制和后端异常</p>
          </div>
          <div class="st-overview-trend-tools">
            <div class="st-chart-legend">
              <span><i style="background: var(--st-chart-1)" />放行</span>
              <span><i style="background: var(--st-danger)" />拦截</span>
              <span><i style="background: var(--st-warn)" />异常</span>
            </div>
            <button
              type="button"
              class="st-icon-btn"
              title="刷新数据"
              aria-label="刷新数据"
              :disabled="loading"
              @click="emit('refresh')"
            >
              <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': loading }" />
            </button>
          </div>
        </header>
        <TimelineChart v-if="stats" :data="stats.timeline" />
        <div v-else class="flex h-[240px] items-center justify-center">
          <span class="st-spinner" />
        </div>
      </section>

      <section class="st-card st-overview-card st-overview-backend">
        <header class="st-overview-card-head">
          <div>
            <h2 class="st-card-title">Subconverter 后端</h2>
            <p class="st-card-desc">
              {{ poolStrategy }} · 最多尝试 {{ pool?.routing.maxAttempts ?? 2 }} 次
            </p>
          </div>
          <span
            class="st-pill st-pill--dot shrink-0"
            :class="(pool?.summary.healthy ?? 0) > 0 ? 'st-pill--ok' : 'st-pill--danger'"
          >
            {{ pool?.summary.healthy ?? 0 }}/{{ pool?.summary.enabled ?? 0 }} 在线
          </span>
        </header>

        <div class="st-backend-list">
          <div v-for="b in poolBackends" :key="b.id" class="st-backend-row">
            <span class="st-backend-avatar"><Server class="h-4 w-4" /></span>
            <div class="min-w-0 flex-1">
              <div class="flex flex-wrap items-center gap-2">
                <span class="truncate text-[0.82rem] font-semibold text-ink">{{ b.name }}</span>
                <span
                  class="st-pill"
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
              <div class="mono mt-1 truncate text-[11px] text-ink-3" :title="b.url">{{ b.url }}</div>
            </div>
            <div class="shrink-0 text-right">
              <div class="mono text-[0.76rem] font-medium text-ink-2">
                {{
                  b.ewmaLatencyMs != null
                    ? b.ewmaLatencyMs + " ms"
                    : b.probeLatencyMs != null
                      ? b.probeLatencyMs + " ms"
                      : "—"
                }}
              </div>
              <div class="mt-0.5 text-[10.5px] text-ink-3">权重 {{ b.weight }}</div>
            </div>
          </div>
          <p v-if="poolBackends.length === 0" class="st-backend-empty">尚未配置后端节点</p>
        </div>

        <footer class="st-overview-backend-foot">
          <div class="grid grid-cols-3 gap-2">
            <UiButton
              :disabled="runningAction !== null"
              variant="quiet"
              size="sm"
              @click="runBackendAction('readconf', '重新加载配置')"
            >
              {{ runningAction === "readconf" ? "执行中" : "重新加载配置" }}
            </UiButton>
            <UiButton
              :disabled="runningAction !== null"
              variant="quiet"
              size="sm"
              @click="runBackendAction('refreshrules', '刷新规则')"
            >
              {{ runningAction === "refreshrules" ? "执行中" : "刷新规则" }}
            </UiButton>
            <UiButton
              :disabled="runningAction !== null"
              variant="quiet"
              size="sm"
              @click="runBackendAction('flushcache', '清除缓存')"
            >
              {{ runningAction === "flushcache" ? "执行中" : "清除缓存" }}
            </UiButton>
          </div>
          <UiButton variant="ghost" size="sm" class="w-full" @click="emit('manageBackends')">
            管理后端节点 →
          </UiButton>
        </footer>
      </section>
    </div>

    <section class="st-ranking-grid" aria-label="高频排行">
      <div v-for="group in rankingGroups" :key="group.key" class="st-card st-ranking-card">
        <header class="st-ranking-head">
          <div class="st-ranking-title">
            <component :is="group.icon" class="h-4 w-4" />
            <h2 class="st-card-title">{{ group.title }}</h2>
          </div>
          <span class="st-ranking-count">前 5</span>
        </header>

        <div v-if="group.items.length > 0" class="st-rank-list">
          <div v-for="(item, idx) in group.items" :key="item.value" class="st-rank-row group">
            <button
              type="button"
              class="st-rank-main"
              :title="`查看 ${item.value} 的请求日志`"
              @click="emit('jumpToLogs', group.filter(item.value))"
            >
              <span class="st-rank-index mono">{{ String(idx + 1).padStart(2, "0") }}</span>
              <span class="mono st-rank-value">{{ item.value }}</span>
              <span class="mono st-rank-num">{{ item.count }}</span>
            </button>
            <button
              type="button"
              class="st-icon-btn st-icon-btn--danger st-rank-ban"
              :title="`拉黑该${group.title.replace('高频', '').replace('客户端 ', '')}`"
              @click="emit('quickBan', { type: group.banType, pattern: item.value, reason: group.banReason })"
            >
              <ShieldBan class="h-3.5 w-3.5" />
            </button>
          </div>
        </div>
        <p v-else class="st-ranking-empty">{{ group.empty }}</p>
      </div>
    </section>
  </div>
</template>
