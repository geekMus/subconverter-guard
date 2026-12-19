<script setup lang="ts">
import type { BlacklistEntry, BlacklistType } from "@shared/types";
import { Plus, RefreshCw, ShieldBan, Trash2 } from "lucide-vue-next";
import { onMounted, ref } from "vue";
import { api } from "../api";
import { BLACKLIST_TYPE_META, formatExpiry, formatTime } from "../format";

const emit = defineEmits<{
  openAdd: [type?: BlacklistType];
  notify: [msg: string, tone?: "ok" | "err"];
  changed: [];
}>();

const filterType = ref<string>("all");
const rules = ref<BlacklistEntry[]>([]);
const loading = ref(false);

const FILTER_TABS: Array<{ key: string; label: string }> = [
  { key: "all", label: "全部" },
  { key: "ip", label: "IP" },
  { key: "cidr", label: "CIDR" },
  { key: "domain", label: "域名" },
  { key: "url", label: "订阅 URL" },
  { key: "sub_id", label: "订阅 ID" },
  { key: "ua", label: "User-Agent" },
];

async function load() {
  loading.value = true;
  try {
    rules.value = await api.blacklist(filterType.value);
  } catch (err) {
    emit("notify", `加载黑名单失败：${err instanceof Error ? err.message : "unknown"}`, "err");
  } finally {
    loading.value = false;
  }
}

async function toggleRule(rule: BlacklistEntry) {
  try {
    const updated = await api.updateBlacklist(rule.id, { enabled: !rule.enabled });
    const idx = rules.value.findIndex((r) => r.id === rule.id);
    if (idx !== -1) rules.value[idx] = updated;
    emit("notify", updated.enabled ? "已启用规则" : "已暂停规则", "ok");
    emit("changed");
  } catch (err) {
    emit("notify", `操作失败：${err instanceof Error ? err.message : "unknown"}`, "err");
  }
}

async function removeRule(rule: BlacklistEntry) {
  if (!window.confirm(`确认删除规则「${rule.pattern}」吗？`)) return;
  try {
    await api.deleteBlacklist(rule.id);
    rules.value = rules.value.filter((r) => r.id !== rule.id);
    emit("notify", "规则已删除", "ok");
    emit("changed");
  } catch (err) {
    emit("notify", `删除失败：${err instanceof Error ? err.message : "unknown"}`, "err");
  }
}

function selectTab(key: string) {
  filterType.value = key;
  load();
}

defineExpose({ reload: load });

onMounted(() => {
  load();
});
</script>

<template>
  <div class="space-y-4">
    <div class="flex flex-wrap items-center justify-between gap-3">
      <div>
        <h2 class="text-main text-lg font-semibold tracking-tight">黑名单管理</h2>
        <p class="text-dim text-xs">支持封禁 IP、CIDR 网段、订阅域名、订阅 URL、订阅 ID 及 User-Agent</p>
      </div>
      <div class="flex items-center gap-2">
        <button
          type="button"
          class="panel text-sub hover:text-main inline-flex items-center gap-1.5 rounded-lg px-3 py-1.5 text-xs font-medium transition"
          @click="load"
        >
          <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': loading }" />
          刷新
        </button>
        <button
          type="button"
          class="inline-flex items-center gap-1.5 rounded-lg bg-rose-600 px-3 py-1.5 text-xs font-medium text-white transition hover:bg-rose-500"
          @click="emit('openAdd', filterType === 'all' ? 'ip' : (filterType as BlacklistType))"
        >
          <Plus class="h-3.5 w-3.5" />
          添加规则
        </button>
      </div>
    </div>

    <!-- Type tabs -->
    <div class="flex flex-wrap gap-1.5">
      <button
        v-for="tab in FILTER_TABS"
        :key="tab.key"
        type="button"
        class="rounded-lg border px-3 py-1.5 text-xs font-medium transition"
        :class="
          filterType === tab.key
            ? 'border-sky-500/40 bg-sky-500/12 text-sky-600 dark:text-sky-400'
            : 'border-line text-sub hover:text-main'
        "
        @click="selectTab(tab.key)"
      >
        {{ tab.label }}
      </button>
    </div>

    <!-- Table -->
    <div class="panel overflow-hidden rounded-xl">
      <div class="overflow-x-auto">
        <table class="w-full min-w-[780px] text-left text-xs">
          <thead class="subtle-bg text-dim border-b border-line">
            <tr>
              <th class="px-4 py-2.5 font-medium">类型</th>
              <th class="px-4 py-2.5 font-medium">匹配规则</th>
              <th class="px-4 py-2.5 font-medium">备注</th>
              <th class="px-4 py-2.5 font-medium">命中次数</th>
              <th class="px-4 py-2.5 font-medium">有效期</th>
              <th class="px-4 py-2.5 font-medium">状态</th>
              <th class="px-4 py-2.5 text-right font-medium">操作</th>
            </tr>
          </thead>
          <tbody class="divide-y divide-slate-200/70 dark:divide-slate-800/80">
            <tr v-for="rule in rules" :key="rule.id" class="hover:bg-slate-500/5 transition">
              <td class="whitespace-nowrap px-4 py-3">
                <span class="subtle-bg text-sub rounded-md px-2 py-0.5 text-[11px] font-medium">
                  {{ BLACKLIST_TYPE_META[rule.type].label }}
                </span>
                <span
                  v-if="rule.createdBy === 'auto'"
                  class="ml-1 rounded bg-amber-500/12 px-1.5 py-0.5 text-[10px] text-amber-600 dark:text-amber-400"
                >
                  自动
                </span>
              </td>
              <td class="mono text-main max-w-[260px] break-all px-4 py-3 font-medium">{{ rule.pattern }}</td>
              <td class="text-sub max-w-[220px] truncate px-4 py-3">{{ rule.reason || "—" }}</td>
              <td class="mono text-sub whitespace-nowrap px-4 py-3">
                <span>{{ rule.hitCount }}</span>
                <span v-if="rule.lastHitAt" class="text-dim ml-1.5 text-[10px]">
                  ({{ formatTime(rule.lastHitAt) }})
                </span>
              </td>
              <td class="text-sub whitespace-nowrap px-4 py-3">{{ formatExpiry(rule.expiresAt) }}</td>
              <td class="whitespace-nowrap px-4 py-3">
                <button
                  type="button"
                  class="inline-flex items-center gap-1 rounded-full border px-2.5 py-0.5 text-[11px] font-medium transition"
                  :class="
                    rule.enabled
                      ? 'border-emerald-500/25 bg-emerald-500/12 text-emerald-600 dark:text-emerald-400'
                      : 'border-line text-dim'
                  "
                  @click="toggleRule(rule)"
                >
                  {{ rule.enabled ? "已启用" : "已停用" }}
                </button>
              </td>
              <td class="whitespace-nowrap px-4 py-3 text-right">
                <button
                  type="button"
                  class="text-dim hover:bg-rose-500/10 hover:text-rose-500 rounded-md p-1.5 transition"
                  title="删除规则"
                  @click="removeRule(rule)"
                >
                  <Trash2 class="h-3.5 w-3.5" />
                </button>
              </td>
            </tr>
            <tr v-if="!loading && rules.length === 0">
              <td colspan="7" class="text-dim py-12 text-center text-sm">
                <ShieldBan class="mx-auto mb-2 h-6 w-6 opacity-40" />
                当前分类暂无黑名单规则
              </td>
            </tr>
          </tbody>
        </table>
      </div>
    </div>
  </div>
</template>
