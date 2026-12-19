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
      sub: s ? `近 ${s.windowHours}h 共 ${s.totalRequests}` : "",
      icon: Activity,
      tone: "text-sky-500 bg-sky-500/10",
    },
    {
      label: "已拦截",
      value: s ? (s.blockedRequests + s.ratelimitedRequests).toLocaleString() : "—",
      sub: s ? `黑名单 ${s.blockedRequests} · 限流 ${s.ratelimitedRequests}` : "",
      icon: ShieldAlert,
      tone: "text-rose-500 bg-rose-500/10",
    },
    {
      label: "活跃 IP",
      value: s ? s.uniqueIps.toLocaleString() : "—",
      sub: s ? `生效规则 ${s.activeBlacklistRules} 条` : "",
      icon: Users,
      tone: "text-emerald-500 bg-emerald-500/10",
    },
    {
      label: "平均耗时",
      value: s ? `${s.avgLatencyMs} ms` : "—",
      sub: s ? `上游异常 ${s.errorRequests} 次` : "",
      icon: Clock,
      tone: "text-amber-500 bg-amber-500/10",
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
  <div class="space-y-5">
    <!-- Top bar -->
    <div class="flex flex-wrap items-center justify-between gap-3">
      <div>
        <h2 class="text-main text-lg font-semibold tracking-tight">运行概览</h2>
        <p class="text-dim text-xs">近 24 小时请求监控、拦截统计与高频来源排行</p>
      </div>
      <button
        type="button"
        class="panel text-sub hover:text-main inline-flex items-center gap-1.5 rounded-lg px-3 py-1.5 text-xs font-medium transition"
        :disabled="loading"
        @click="emit('refresh')"
      >
        <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': loading }" />
        刷新数据
      </button>
    </div>

    <!-- KPI Cards -->
    <div class="grid grid-cols-1 gap-4 sm:grid-cols-2 xl:grid-cols-4">
      <div v-for="card in cards" :key="card.label" class="panel rounded-xl p-4">
        <div class="flex items-center justify-between">
          <span class="text-dim text-xs font-medium">{{ card.label }}</span>
          <div class="flex h-8 w-8 items-center justify-center rounded-lg" :class="card.tone">
            <component :is="card.icon" class="h-4 w-4" />
          </div>
        </div>
        <div class="mono text-main mt-2 text-2xl font-semibold tracking-tight">{{ card.value }}</div>
        <div class="text-dim mt-1 text-xs">{{ card.sub }}</div>
      </div>
    </div>

    <!-- Chart + Backend status -->
    <div class="grid grid-cols-1 gap-4 xl:grid-cols-3">
      <div class="panel rounded-xl p-5 xl:col-span-2">
        <div class="mb-3 flex flex-wrap items-center justify-between gap-2">
          <div>
            <h3 class="text-main text-sm font-semibold">请求与拦截趋势</h3>
            <p class="text-dim text-xs">按小时聚合（含黑名单拦截与频率限制）</p>
          </div>
          <div class="text-dim flex items-center gap-3 text-xs">
            <span class="flex items-center gap-1.5">
              <span class="h-2.5 w-2.5 rounded-xs bg-sky-500/80" />
              请求总数
            </span>
            <span class="flex items-center gap-1.5">
              <span class="h-2.5 w-2.5 rounded-xs bg-rose-500/90" />
              拦截数
            </span>
          </div>
        </div>
        <TimelineChart v-if="stats" :data="stats.timeline" />
        <div v-else class="text-dim flex h-[210px] items-center justify-center text-sm">加载中...</div>
      </div>

      <div class="panel flex flex-col justify-between rounded-xl p-5">
        <div>
          <div class="flex items-center justify-between">
            <div class="flex items-center gap-2">
              <Server class="text-dim h-4 w-4" />
              <h3 class="text-main text-sm font-semibold">Subconverter 后端</h3>
            </div>
            <span
              class="inline-flex items-center gap-1.5 rounded-full border px-2.5 py-0.5 text-xs font-medium"
              :class="
                backend?.online
                  ? 'border-emerald-500/25 bg-emerald-500/12 text-emerald-600 dark:text-emerald-400'
                  : 'border-rose-500/25 bg-rose-500/12 text-rose-600 dark:text-rose-400'
              "
            >
              <span
                class="h-1.5 w-1.5 rounded-full"
                :class="backend?.online ? 'bg-emerald-500' : 'bg-rose-500'"
              />
              {{ backend?.online ? "在线" : "离线" }}
            </span>
          </div>

          <dl class="mt-4 space-y-2.5 text-xs">
            <div class="flex items-center justify-between gap-2">
              <dt class="text-dim">上游地址</dt>
              <dd class="mono text-main truncate">{{ backend?.upstreamUrl ?? "—" }}</dd>
            </div>
            <div class="flex items-center justify-between gap-2">
              <dt class="text-dim">后端版本</dt>
              <dd class="mono text-main truncate">{{ backend?.version ?? "—" }}</dd>
            </div>
            <div class="flex items-center justify-between gap-2">
              <dt class="text-dim">探活延迟</dt>
              <dd class="mono text-main">{{ backend?.latencyMs != null ? `${backend.latencyMs} ms` : "—" }}</dd>
            </div>
            <div v-if="backend?.error" class="rounded-lg bg-rose-500/10 px-2.5 py-1.5 text-rose-500">
              {{ backend.error }}
            </div>
          </dl>
        </div>

        <div class="mt-5 grid grid-cols-3 gap-2 border-t border-line pt-4">
          <button
            type="button"
            class="border-line text-sub hover:text-main hover:border-sky-500/50 rounded-lg border px-2 py-2 text-xs font-medium transition disabled:opacity-50"
            :disabled="runningAction !== null"
            @click="runBackendAction('readconf', '重载配置')"
          >
            {{ runningAction === "readconf" ? "执行中" : "重载配置" }}
          </button>
          <button
            type="button"
            class="border-line text-sub hover:text-main hover:border-sky-500/50 rounded-lg border px-2 py-2 text-xs font-medium transition disabled:opacity-50"
            :disabled="runningAction !== null"
            @click="runBackendAction('refreshrules', '刷新规则')"
          >
            {{ runningAction === "refreshrules" ? "执行中" : "刷新规则" }}
          </button>
          <button
            type="button"
            class="border-line text-sub hover:text-main hover:border-sky-500/50 rounded-lg border px-2 py-2 text-xs font-medium transition disabled:opacity-50"
            :disabled="runningAction !== null"
            @click="runBackendAction('flushcache', '清理缓存')"
          >
            {{ runningAction === "flushcache" ? "执行中" : "清理缓存" }}
          </button>
        </div>
      </div>
    </div>

    <!-- Top Rankings -->
    <div class="grid grid-cols-1 gap-4 lg:grid-cols-3">
      <!-- Top IPs -->
      <div class="panel rounded-xl p-5">
        <div class="mb-3 flex items-center gap-2">
          <Users class="text-dim h-4 w-4" />
          <h3 class="text-main text-sm font-semibold">高频客户端 IP</h3>
        </div>
        <div v-if="stats && stats.topIps.length > 0" class="space-y-1.5">
          <div
            v-for="item in stats.topIps"
            :key="item.value"
            class="subtle-bg group flex items-center justify-between gap-2 rounded-lg px-2.5 py-1.5 text-xs"
          >
            <button
              type="button"
              class="mono text-main hover:text-sky-500 truncate text-left transition"
              @click="emit('jumpToLogs', { ip: item.value })"
            >
              {{ item.value }}
            </button>
            <div class="flex shrink-0 items-center gap-2">
              <span class="mono text-dim">{{ item.count }}</span>
              <button
                type="button"
                title="拉黑该 IP"
                class="text-dim opacity-70 hover:text-rose-500 hover:opacity-100 transition"
                @click="emit('quickBan', { type: 'ip', pattern: item.value, reason: '概览高频 IP 拉黑' })"
              >
                <ShieldBan class="h-3.5 w-3.5" />
              </button>
            </div>
          </div>
        </div>
        <p v-else class="text-dim py-6 text-center text-xs">暂无数据</p>
      </div>

      <!-- Top Sub IDs -->
      <div class="panel rounded-xl p-5">
        <div class="mb-3 flex items-center gap-2">
          <Activity class="text-dim h-4 w-4" />
          <h3 class="text-main text-sm font-semibold">高频订阅 ID</h3>
        </div>
        <div v-if="stats && stats.topSubIds.length > 0" class="space-y-1.5">
          <div
            v-for="item in stats.topSubIds"
            :key="item.value"
            class="subtle-bg flex items-center justify-between gap-2 rounded-lg px-2.5 py-1.5 text-xs"
          >
            <button
              type="button"
              class="mono text-main hover:text-sky-500 truncate text-left transition"
              @click="emit('jumpToLogs', { subId: item.value })"
            >
              {{ item.value }}
            </button>
            <div class="flex shrink-0 items-center gap-2">
              <span class="mono text-dim">{{ item.count }}</span>
              <button
                type="button"
                title="拉黑该订阅 ID"
                class="text-dim opacity-70 hover:text-rose-500 hover:opacity-100 transition"
                @click="emit('quickBan', { type: 'sub_id', pattern: item.value, reason: '概览高频订阅 ID 拉黑' })"
              >
                <ShieldBan class="h-3.5 w-3.5" />
              </button>
            </div>
          </div>
        </div>
        <p v-else class="text-dim py-6 text-center text-xs">暂无提取到订阅 ID</p>
      </div>

      <!-- Top Domains -->
      <div class="panel rounded-xl p-5">
        <div class="mb-3 flex items-center gap-2">
          <Globe class="text-dim h-4 w-4" />
          <h3 class="text-main text-sm font-semibold">高频订阅源域名</h3>
        </div>
        <div v-if="stats && stats.topDomains.length > 0" class="space-y-1.5">
          <div
            v-for="item in stats.topDomains"
            :key="item.value"
            class="subtle-bg flex items-center justify-between gap-2 rounded-lg px-2.5 py-1.5 text-xs"
          >
            <button
              type="button"
              class="mono text-main hover:text-sky-500 truncate text-left transition"
              @click="emit('jumpToLogs', { domain: item.value })"
            >
              {{ item.value }}
            </button>
            <div class="flex shrink-0 items-center gap-2">
              <span class="mono text-dim">{{ item.count }}</span>
              <button
                type="button"
                title="拉黑该域名"
                class="text-dim opacity-70 hover:text-rose-500 hover:opacity-100 transition"
                @click="emit('quickBan', { type: 'domain', pattern: item.value, reason: '概览高频域名拉黑' })"
              >
                <ShieldBan class="h-3.5 w-3.5" />
              </button>
            </div>
          </div>
        </div>
        <p v-else class="text-dim py-6 text-center text-xs">暂无订阅源域名</p>
      </div>
    </div>
  </div>
</template>
