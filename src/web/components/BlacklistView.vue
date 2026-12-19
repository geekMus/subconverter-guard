<script setup lang="ts">
import type { BlacklistEntry, BlacklistType } from "@shared/types";
import { Plus, RefreshCw, ShieldBan, Trash2 } from "lucide-vue-next";
import { computed, onMounted, ref } from "vue";
import { api } from "../api";
import { BLACKLIST_TYPE_META, formatExpiry, formatTime } from "../format";
import ConfirmDialog from "./ui/ConfirmDialog.vue";
import EmptyState from "./ui/EmptyState.vue";
import UiSwitch from "./ui/UiSwitch.vue";

const emit = defineEmits<{
  openAdd: [type?: BlacklistType];
  notify: [msg: string, tone?: "ok" | "err"];
  changed: [];
}>();

const filterType = ref<string>("all");
const rules = ref<BlacklistEntry[]>([]);
const loading = ref(false);
const pendingDelete = ref<BlacklistEntry | null>(null);
const deleting = ref(false);

const FILTER_TABS: Array<{ key: string; label: string }> = [
  { key: "all", label: "全部" },
  { key: "ip", label: "IP" },
  { key: "cidr", label: "CIDR" },
  { key: "domain", label: "域名" },
  { key: "url", label: "订阅 URL" },
  { key: "sub_id", label: "订阅 ID" },
  { key: "ua", label: "User-Agent" },
];

const counts = computed<Record<string, number>>(() => {
  const result: Record<string, number> = { all: rules.value.length };
  for (const rule of rules.value) {
    result[rule.type] = (result[rule.type] ?? 0) + 1;
  }
  return result;
});

const filteredRules = computed(() =>
  filterType.value === "all" ? rules.value : rules.value.filter((r) => r.type === filterType.value),
);

async function load() {
  loading.value = true;
  try {
    rules.value = await api.blacklist();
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

function requestRemove(rule: BlacklistEntry) {
  pendingDelete.value = rule;
}

async function confirmRemove() {
  const target = pendingDelete.value;
  if (!target) return;
  deleting.value = true;
  try {
    await api.deleteBlacklist(target.id);
    rules.value = rules.value.filter((r) => r.id !== target.id);
    pendingDelete.value = null;
    emit("notify", "规则已删除", "ok");
    emit("changed");
  } catch (err) {
    emit("notify", `删除失败：${err instanceof Error ? err.message : "unknown"}`, "err");
  } finally {
    deleting.value = false;
  }
}

function addType(): BlacklistType {
  return filterType.value === "all" ? "ip" : (filterType.value as BlacklistType);
}

defineExpose({ reload: load });

onMounted(() => {
  load();
});
</script>

<template>
  <div class="space-y-4">
    <div class="flex flex-wrap items-end justify-between gap-3">
      <div>
        <p class="st-eyebrow">Blacklist</p>
        <h2
          class="mt-1.5 font-display text-[1.55rem] leading-tight font-semibold tracking-[-0.03em] text-ink"
        >
          黑名单管理
        </h2>
        <p class="mt-1 text-[0.82rem] text-ink-3">
          支持封禁 IP、CIDR 网段、订阅域名、订阅 URL、订阅 ID 及 User-Agent
        </p>
      </div>
      <div class="flex items-center gap-2">
        <button
          type="button"
          class="st-btn st-btn--quiet st-btn--sm"
          :disabled="loading"
          @click="load"
        >
          <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': loading }" />
          刷新
        </button>
        <button
          type="button"
          class="st-btn st-btn--primary st-btn--sm"
          @click="emit('openAdd', addType())"
        >
          <Plus class="h-3.5 w-3.5" />
          添加规则
        </button>
      </div>
    </div>

    <!-- Type filter -->
    <div class="overflow-x-auto pb-1">
      <div class="st-seg w-max">
        <button
          v-for="tab in FILTER_TABS"
          :key="tab.key"
          type="button"
          class="st-seg__item"
          :class="{ 'st-seg__item--active': filterType === tab.key }"
          @click="filterType = tab.key"
        >
          {{ tab.label }}
          <span class="st-seg__count">{{ counts[tab.key] ?? 0 }}</span>
        </button>
      </div>
    </div>

    <!-- Rules table -->
    <div class="st-card overflow-hidden">
      <div class="overflow-x-auto">
        <table class="st-table w-full">
          <thead>
            <tr>
              <th>规则</th>
              <th class="hidden lg:table-cell">备注</th>
              <th class="hidden md:table-cell">命中</th>
              <th class="hidden xl:table-cell">有效期</th>
              <th>状态</th>
              <th class="text-right">操作</th>
            </tr>
          </thead>
          <tbody>
            <tr v-for="rule in filteredRules" :key="rule.id" class="st-table__row">
              <td class="min-w-0">
                <div class="flex flex-wrap items-center gap-x-2 gap-y-1">
                  <span class="st-pill shrink-0">{{ BLACKLIST_TYPE_META[rule.type].label }}</span>
                  <span v-if="rule.createdBy === 'auto'" class="st-pill st-pill--warn shrink-0">
                    自动
                  </span>
                  <span class="mono font-medium break-all text-ink">{{ rule.pattern }}</span>
                </div>
              </td>
              <td class="hidden max-w-[220px] truncate text-ink-2 lg:table-cell" :title="rule.reason">
                {{ rule.reason || "—" }}
              </td>
              <td class="hidden whitespace-nowrap md:table-cell">
                <div class="mono text-ink">{{ rule.hitCount }}</div>
                <div v-if="rule.lastHitAt" class="text-[10px] text-ink-3">
                  {{ formatTime(rule.lastHitAt) }}
                </div>
              </td>
              <td class="hidden whitespace-nowrap text-ink-2 xl:table-cell">
                {{ formatExpiry(rule.expiresAt) }}
              </td>
              <td class="whitespace-nowrap">
                <div class="flex items-center gap-2">
                  <UiSwitch
                    :model-value="rule.enabled"
                    :label="rule.enabled ? '暂停规则' : '启用规则'"
                    @update:model-value="toggleRule(rule)"
                  />
                  <span class="hidden text-[11px] text-ink-3 sm:inline">
                    {{ rule.enabled ? "启用" : "停用" }}
                  </span>
                </div>
              </td>
              <td class="text-right">
                <button
                  type="button"
                  class="st-icon-btn st-icon-btn--danger h-8 w-8"
                  title="删除规则"
                  aria-label="删除规则"
                  @click="requestRemove(rule)"
                >
                  <Trash2 class="h-3.5 w-3.5" />
                </button>
              </td>
            </tr>

            <tr v-if="!loading && filteredRules.length === 0">
              <td colspan="6" class="!p-0">
                <EmptyState
                  :icon="ShieldBan"
                  title="当前分类暂无黑名单规则"
                  description="添加一条拦截规则后，命中请求会立即被网关以 403 拒绝"
                >
                  <template #action>
                    <button
                      type="button"
                      class="st-btn st-btn--primary st-btn--sm"
                      @click="emit('openAdd', addType())"
                    >
                      <Plus class="h-3.5 w-3.5" />
                      添加规则
                    </button>
                  </template>
                </EmptyState>
              </td>
            </tr>
          </tbody>
        </table>
      </div>
    </div>

    <ConfirmDialog
      :open="pendingDelete !== null"
      title="删除黑名单规则"
      :message="pendingDelete ? `确认删除规则「${pendingDelete.pattern}」吗？删除后不再拦截对应请求。` : ''"
      confirm-label="删除规则"
      :loading="deleting"
      @update:open="(value) => !value && (pendingDelete = null)"
      @confirm="confirmRemove"
    />
  </div>
</template>
