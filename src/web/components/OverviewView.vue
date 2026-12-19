<script setup lang="ts">
import type { BackendAction, BackendStatus, DashboardStats } from "@shared/types";
import {
  Activity,
  Clock,
  Globe,
  RefreshCw,
  Server,
  ShieldAlert,
  ShieldBan,
  Users,
} from "lucide-vue-next";
import { computed, ref } from "vue";
import { api } from "../api";
import TimelineChart from "./TimelineChart.vue";

const props = defineProps<{
  stats: DashboardStats | null;
  backend: BackendStatus | null;
  loading: boolean;
}>();

const emit = defineEmits<{
  refresh: [];
  jumpToLogs: [filter: { ip?: string; domain?: string; subId?: string; target?: string }];
  quickBan: [payload: { type: "ip" | "domain" | "sub_id"; pattern: string; reason: string }];
  notify: [msg: string, tone?: "ok" | "err"];
}>();

const runningAction = ref<BackendAction | null>(null);

const cards = computed(() => {
  const s = props.stats;
  return [
    {
      label: "今日请求",
      value: s ? s.todayRequests.toLocaleString() : "—",
      sub: s ? `近 ${s.windowHours}h 共 ${s.totalRequests.toLocaleString()} 次` : "等待数据",
      icon: Activity,
      tone: "bg-brand-soft text-brand-text",
    },
    {
      label: "已拦截",
      value: s ? (s.blockedRequests + s.ratelimitedRequests).toLocaleString() : "—",
      sub: s ? `黑名单 ${s.blockedRequests} · 限流 ${s.ratelimitedRequests}` : "等待数据",
      icon: ShieldAlert,
      tone: "bg-danger-soft text-danger",
    },
    {
      label: "活跃 IP",
      value: s ? s.uniqueIps.toLocaleString() : "—",
      sub: s ? `生效规则 ${s.activeBlacklistRules} 条` : "等待数据",
      icon: Users,
      tone: "bg-ok-soft text-ok",
    },
    {
      label: "平均耗时",
      value: s ? `${s.avgLatencyMs} ms` : "—",
      sub: s ? `上游异常 ${s.errorRequests} 次` : "等待数据",
      icon: Clock,
      tone: "bg-warn-soft text-warn",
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
      banReason: "概览高频 IP 拉黑",
      filter: (value: string) => ({ ip: value }),
    },
    {
      key: "subids",
      title: "高频订阅 ID",
      icon: Activity,
      empty: "暂无提取到订阅 ID",
      items: (s?.topSubIds ?? []).slice(0, 5),
      banType: "sub_id" as const,
      banReason: "概览高频订阅 ID 拉黑",
      filter: (value: string) => ({ subId: value }),
    },
    {
      key: "domains",
      title: "高频订阅源域名",
      icon: Globe,
      empty: "暂无订阅源域名",
      items: (s?.topDomains ?? []).slice(0, 5),
      banType: "domain" as const,
      banReason: "概览高频域名拉黑",
      filter: (value: string) => ({ domain: value }),
    },
  ];
});

async function runBackendAction(action: BackendAction, label: string) {
  runningAction.value = action;
  try {
    const res = await api.backendAction(action);
    if (res.ok) {
      emit("notify", `${label}成功：${res.body || "done"}`, "ok");
    } else {
      emit("notify", `${label}失败（HTTP ${res.status}）：${res.body}`, "err");
    }
    emit("refresh");
  } catch (err) {
    emit("notify", `${label}出错：${err instanceof Error ? err.message : "unknown"}`, "err");
  } finally {
    runningAction.value = null;
  }
}
</script>

<template>
  <div class="space-y-4">
    <!-- Page header -->
    <div class="flex flex-wrap items-end justify-between gap-3">
      <div>
        <p class="st-eyebrow">Overview</p>
        <h2
          class="mt-1.5 font-display text-[1.55rem] leading-tight font-semibold tracking-[-0.03em] text-ink"
        >
          运行概览
        </h2>
        <p class="mt-1 text-[0.82rem] text-ink-3">
          近 24 小时请求监控、拦截统计与高频来源排行
        </p>
      </div>
      <button
        type="button"
        class="st-btn st-btn--quiet st-btn--sm"
        :disabled="loading"
        @click="emit('refresh')"
      >
        <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': loading }" />
        刷新数据
      </button>
    </div>

    <!-- KPI cards -->
    <div class="grid grid-cols-2 gap-3 sm:gap-3.5 xl:grid-cols-4">
      <div v-for="card in cards" :key="card.label" class="st-card st-card--hover p-4 sm:p-5">
        <div class="flex items-start justify-between gap-2 sm:gap-3">
          <div class="min-w-0">
            <p class="text-[0.74rem] font-medium text-ink-3 sm:text-[0.76rem]">{{ card.label }}</p>
            <p
              class="mt-2.5 font-display text-[1.4rem] leading-none font-semibold tracking-[-0.03em] text-ink tabular-nums sm:text-[1.8rem]"
            >
              {{ card.value }}
            </p>
          </div>
          <div
            class="flex h-8 w-8 shrink-0 items-center justify-center rounded-xl sm:h-9 sm:w-9"
            :class="card.tone"
          >
            <component :is="card.icon" class="h-4 w-4" />
          </div>
        </div>
        <p class="mt-3 truncate text-[0.72rem] text-ink-3 sm:mt-3.5 sm:text-[0.74rem]" :title="card.sub">
          {{ card.sub }}
        </p>
      </div>
    </div>

    <!-- Trend + backend status -->
    <div class="grid grid-cols-1 gap-3.5 xl:grid-cols-3">
      <div class="st-card p-5 xl:col-span-2">
        <div class="mb-4 flex flex-wrap items-start justify-between gap-3">
          <div>
            <h3 class="font-display text-[0.95rem] font-semibold text-ink">请求与拦截趋势</h3>
            <p class="mt-0.5 text-xs text-ink-3">按小时聚合，含黑名单拦截、限流与上游异常</p>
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
              <p class="mt-0.5 text-[11px] text-ink-3">上游服务探活</p>
            </div>
          </div>
          <span
            class="st-pill st-pill--dot"
            :class="backend?.online ? 'st-pill--ok' : 'st-pill--danger'"
          >
            {{ backend?.online ? "在线" : "离线" }}
          </span>
        </div>

        <dl class="mt-5 mb-5 space-y-0 text-xs">
          <div class="flex items-center justify-between gap-3 border-b border-line py-2.5 last:border-0">
            <dt class="shrink-0 text-ink-3">上游地址</dt>
            <dd class="mono min-w-0 truncate text-[0.72rem] text-ink" :title="backend?.upstreamUrl">
              {{ backend?.upstreamUrl ?? "—" }}
            </dd>
          </div>
          <div class="flex items-center justify-between gap-3 border-b border-line py-2.5 last:border-0">
            <dt class="shrink-0 text-ink-3">后端版本</dt>
            <dd class="mono min-w-0 truncate text-[0.72rem] text-ink" :title="backend?.version ?? ''">
              {{ backend?.version ?? "—" }}
            </dd>
          </div>
          <div class="flex items-center justify-between gap-3 border-b border-line py-2.5 last:border-0">
            <dt class="shrink-0 text-ink-3">探活延迟</dt>
            <dd class="mono text-[0.72rem] text-ink">
              {{ backend?.latencyMs != null ? `${backend.latencyMs} ms` : "—" }}
            </dd>
          </div>
        </dl>

        <p
          v-if="backend?.error"
          class="mt-3 rounded-field bg-danger-soft px-3 py-2 text-[0.72rem] leading-relaxed text-danger"
        >
          {{ backend.error }}
        </p>

        <div class="mt-auto grid grid-cols-3 gap-2 border-t border-line pt-4">
          <button
            type="button"
            class="st-btn st-btn--quiet st-btn--sm h-8 px-2 text-[0.74rem]"
            :disabled="runningAction !== null"
            @click="runBackendAction('readconf', '重载配置')"
          >
            {{ runningAction === "readconf" ? "执行中" : "重载配置" }}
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
            @click="runBackendAction('flushcache', '清理缓存')"
          >
            {{ runningAction === "flushcache" ? "执行中" : "清理缓存" }}
          </button>
        </div>
      </div>
    </div>

    <!-- Rankings -->
    <div class="grid grid-cols-1 gap-3.5 lg:grid-cols-3">
      <div v-for="group in rankingGroups" :key="group.key" class="st-card p-5">
        <div class="flex items-center justify-between gap-2">
          <div class="flex items-center gap-2">
            <component :is="group.icon" class="h-4 w-4 text-ink-3" />
            <h3 class="font-display text-[0.92rem] font-semibold text-ink">{{ group.title }}</h3>
          </div>
          <span class="st-pill">TOP 5</span>
        </div>

        <div v-if="group.items.length > 0" class="mt-3.5 space-y-0.5">
          <div
            v-for="(item, idx) in group.items"
            :key="item.value"
            class="group -mx-2 flex items-center gap-2.5 rounded-lg px-2 py-2 transition-colors hover:bg-soft"
          >
            <span class="mono w-5 shrink-0 text-[10px] text-ink-3">
              {{ String(idx + 1).padStart(2, "0") }}
            </span>
            <button
              type="button"
              class="mono min-w-0 flex-1 truncate text-left text-xs text-ink transition-colors hover:text-brand-text"
              :title="item.value"
              @click="emit('jumpToLogs', group.filter(item.value))"
            >
              {{ item.value }}
            </button>
            <span class="mono shrink-0 text-[11px] text-ink-3">{{ item.count }}</span>
            <button
              type="button"
              class="st-icon-btn st-icon-btn--danger h-7 w-7 opacity-0 transition-opacity group-hover:opacity-100 focus-visible:opacity-100 max-lg:opacity-100"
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
