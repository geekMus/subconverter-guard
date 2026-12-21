<script setup lang="ts">
import type { BlacklistEntry, BlacklistType } from "@shared/types";
import { Plus, RefreshCw, ShieldBan, Trash2 } from "lucide-vue-next";
import { computed, onMounted, reactive, ref } from "vue";
import { api } from "../api";
import { BLACKLIST_TYPE_META, formatExpiry, formatTime } from "../format";
import ConfirmDialog from "./ui/ConfirmDialog.vue";
import EmptyState from "./ui/EmptyState.vue";
import UiSegmented from "./ui/UiSegmented.vue";
import UiSwitch from "./ui/UiSwitch.vue";
import UiButton from "./ui/UiButton.vue";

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
const togglingIds = reactive(new Set<number>());

const FILTER_TABS: Array<{ key: string; label: string }> = [
  { key: "all", label: "全部" },
  { key: "ip", label: "IP" },
  { key: "cidr", label: "IP 网段" },
  { key: "domain", label: "域名" },
  { key: "url", label: "订阅地址" },
  { key: "sub_id", label: "订阅 ID" },
  { key: "ua", label: "客户端标识（UA）" },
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

const emptyTitle = computed(() =>
  filterType.value === "all" ? "暂无黑名单规则" : "当前分类暂无规则",
);

const filterTabOptions = computed(() =>
  FILTER_TABS.map((tab) => ({
    value: tab.key,
    label: tab.label,
    count: counts.value[tab.key] ?? 0,
  })),
);

let loadSeq = 0;

async function load() {
  const seq = ++loadSeq;
  loading.value = true;
  try {
    const result = await api.blacklist();
    if (seq === loadSeq) rules.value = result;
  } catch (err) {
    if (seq === loadSeq) {
      emit("notify", `加载黑名单失败：${err instanceof Error ? err.message : "未知错误"}`, "err");
    }
  } finally {
    if (seq === loadSeq) loading.value = false;
  }
}

async function toggleRule(rule: BlacklistEntry) {
  if (togglingIds.has(rule.id)) return;
  togglingIds.add(rule.id);
  try {
    const updated = await api.updateBlacklist(rule.id, { enabled: !rule.enabled });
    const idx = rules.value.findIndex((r) => r.id === rule.id);
    if (idx !== -1) rules.value[idx] = updated;
    emit("notify", updated.enabled ? "已启用规则" : "已暂停规则", "ok");
    emit("changed");
  } catch (err) {
    emit("notify", `操作失败：${err instanceof Error ? err.message : "未知错误"}`, "err");
  } finally {
    togglingIds.delete(rule.id);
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
    emit("notify", `删除失败：${err instanceof Error ? err.message : "未知错误"}`, "err");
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
  <div class="st-page st-page--fill">
    <!-- Toolbar: type filter + actions -->
    <div class="st-card st-toolbar-card">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <div class="st-seg-scroll min-w-0 overflow-x-auto">
          <UiSegmented v-model="filterType" :options="filterTabOptions" aria-label="黑名单类型筛选" />
        </div>
        <div class="flex shrink-0 items-center gap-2">
          <UiButton :disabled="loading" @click="load" variant="quiet" size="sm">
            <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': loading }" />
            刷新
          </UiButton>
          <UiButton @click="emit('openAdd', addType())" variant="primary" size="sm">
            <Plus class="h-3.5 w-3.5" />
            添加规则
          </UiButton>
        </div>
      </div>
    </div>

    <!-- Rules table -->
    <div class="st-card st-table-card overflow-hidden">
      <div class="st-table-scroll overflow-x-auto">
        <table class="st-table w-full" :class="{ 'st-table--fill': !loading && filteredRules.length === 0 }">
          <thead>
            <tr>
              <th>规则</th>
              <th class="hidden lg:table-cell">备注</th>
              <th class="hidden md:table-cell">拦截次数</th>
              <th class="hidden xl:table-cell">有效期</th>
              <th>状态</th>
              <th class="text-right">操作</th>
            </tr>
          </thead>
          <tbody>
            <template v-if="loading && rules.length === 0">
              <tr v-for="row in 4" :key="'sk-' + row">
                <td><div class="st-skeleton h-3.5 w-44" /></td>
                <td class="hidden lg:table-cell"><div class="st-skeleton h-3.5 w-28" /></td>
                <td class="hidden md:table-cell"><div class="st-skeleton h-3.5 w-12" /></td>
                <td class="hidden xl:table-cell"><div class="st-skeleton h-3.5 w-20" /></td>
                <td><div class="st-skeleton h-3.5 w-14" /></td>
                <td class="text-right"><div class="st-skeleton ml-auto h-6 w-6" /></td>
              </tr>
            </template>
            <tr v-for="rule in filteredRules" v-else :key="rule.id" class="st-table__row">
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
                <div v-if="rule.lastHitAt" class="text-[10px] text-ink-3" title="最近一次拦截时间">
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
                    :disabled="togglingIds.has(rule.id)"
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
                  :title="emptyTitle"
                  :description="
                    filterType === 'all'
                      ? '可在日志、概览或订阅页快速拉黑，也可点击右上角添加规则'
                      : '切换到其他分类，或点击右上角添加规则'
                  "
                />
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
