<script setup lang="ts">
import type { StorageCleanupResult, StorageCleanupTarget, StorageOverview } from "@shared/types";
import { Database, RefreshCw, Trash2 } from "lucide-vue-next";
import { computed, onMounted, ref } from "vue";
import { api } from "../api";
import { formatBytes, formatInterval, formatTime } from "../format";
import ConfirmDialog from "./ui/ConfirmDialog.vue";
import DataTable from "./ui/DataTable.vue";
import MobileCard from "./ui/MobileCard.vue";
import type { DataTableColumn } from "./ui/dataTable";
import UiButton from "./ui/UiButton.vue";

const emit = defineEmits<{
  notify: [msg: string, tone?: "ok" | "err"];
  cleaned: [];
}>();

interface TableMeta {
  label: string;
  hint: string;
  target?: StorageCleanupTarget;
}

const TABLE_META: Record<string, TableMeta> = {
  request_logs: {
    label: "请求日志",
    hint: "客户端请求、订阅识别与转换结果记录",
    target: "requestLogs",
  },
  admin_audit: {
    label: "操作记录",
    hint: "管理员登录与后台操作审计",
    target: "auditLogs",
  },
  ip_geo: {
    label: "IP 归属地缓存",
    hint: "公网 IP 归属地查询结果（缓存 30 天）",
    target: "ipGeoCache",
  },
  subscription_snapshots: {
    label: "订阅快照",
    hint: "订阅响应原文（压缩/可选加密）与去重记录",
    target: "subscriptionSnapshots",
  },
  subscription_nodes: {
    label: "订阅节点解析",
    hint: "随订阅快照一起清理",
  },
  blacklist: { label: "黑名单规则", hint: "受保护，清理时不会删除" },
  backends: { label: "后端", hint: "受保护，清理时不会删除" },
  settings: { label: "系统设置", hint: "受保护，清理时不会删除" },
  admin_remember_tokens: { label: "记住登录令牌", hint: "受保护，清理时不会删除" },
};

const TARGET_LABELS: Record<StorageCleanupTarget, string> = {
  requestLogs: "请求日志",
  auditLogs: "操作记录",
  ipGeoCache: "IP 归属地缓存",
  subscriptionSnapshots: "订阅快照",
  responseCache: "结果缓存",
};

const ALL_TARGETS: StorageCleanupTarget[] = [
  "requestLogs",
  "auditLogs",
  "ipGeoCache",
  "subscriptionSnapshots",
  "responseCache",
];

const overview = ref<StorageOverview | null>(null);
const loading = ref(true);
const loadError = ref("");
const pendingTargets = ref<StorageCleanupTarget[] | null>(null);
const cleaning = ref(false);

const tableRows = computed(() =>
  (overview.value?.tables ?? []).map((table) => ({
    ...table,
    meta: TABLE_META[table.key] ?? { label: table.key, hint: "" },
  })),
);

const detailRows = computed(() => tableRows.value.filter((table) => table.meta.target));

interface StorageTableRow {
  key: string;
  meta: TableMeta;
  rows: number;
  bytes: number | null;
}

const storageColumns: DataTableColumn<StorageTableRow>[] = [
  { key: "item", label: "数据项", tdClass: "py-2", minWidth: 220, mobileMinWidth: 100 },
  { key: "rows", label: "条数", align: "right", tdClass: "mono", width: 80, mobileWidth: 52 },
  { key: "bytes", label: "占用", align: "right", tdClass: "mono", width: 90, mobileWidth: 72 },
  { key: "actions", label: "操作", align: "right", fixed: "right", tdClass: "whitespace-nowrap", width: 86, mobileWidth: 68 },
];

const storageRows = computed<StorageTableRow[]>(() => [
  ...detailRows.value.map((table) => ({
    key: table.key,
    meta: table.meta,
    rows: table.rows,
    bytes: table.bytes as number | null,
  })),
  {
    key: "response_cache",
    meta: { label: "内存结果缓存", hint: "仅保存在进程内存中，重启后清空" },
    rows: overview.value?.cacheEntries ?? 0,
    bytes: null,
  },
]);

const hasClearableData = computed(() => {
  const data = overview.value;
  if (!data) return false;
  const rows = new Map(data.tables.map((table) => [table.key, table.rows]));
  return (
    (rows.get("request_logs") ?? 0) > 0 ||
    (rows.get("admin_audit") ?? 0) > 0 ||
    (rows.get("ip_geo") ?? 0) > 0 ||
    (rows.get("subscription_snapshots") ?? 0) > 0 ||
    data.cacheEntries > 0
  );
});

const confirmTitle = computed(() => {
  const targets = pendingTargets.value ?? [];
  return targets.length === ALL_TARGETS.length ? "清理全部日志、快照与缓存" : "确认清理数据";
});

const confirmMessage = computed(() => {
  const targets = pendingTargets.value ?? [];
  if (targets.length === 0) return "";
  const names = targets.map((target) => TARGET_LABELS[target]).join("、");
  const allSelected = targets.length === ALL_TARGETS.length;
  const notes: string[] = [];
  if (targets.includes("auditLogs")) {
    notes.push("本次清理操作本身会保留一条新的操作记录");
  }
  if (targets.includes("ipGeoCache")) {
    notes.push("清理后再次查询 IP 归属地时会重新请求外部服务并写入缓存");
  }
  if (targets.includes("subscriptionSnapshots")) {
    notes.push("已保存的订阅响应原文与节点解析结果不可恢复");
  }
  const dbTouched = targets.some((target) => target !== "responseCache");
  const suffix = dbTouched ? "，并压缩数据库释放磁盘空间" : "";
  const list = allSelected ? "全部请求日志、操作记录、IP 归属地缓存、订阅快照与内存结果缓存" : names;
  const noteText = notes.length > 0 ? `（${notes.join("；")}）` : "";
  return `确认清空${list}${noteText}${suffix}？删除后无法恢复，后端、黑名单规则和系统设置会保留。`;
});

async function loadOverview() {
  loading.value = true;
  loadError.value = "";
  try {
    overview.value = await api.storageOverview();
  } catch (err) {
    loadError.value = err instanceof Error ? err.message : "未知错误";
  } finally {
    loading.value = false;
  }
}

function requestCleanup(targets: StorageCleanupTarget[]) {
  if (cleaning.value) return;
  pendingTargets.value = [...targets];
}

function requestAllCleanup() {
  requestCleanup(ALL_TARGETS);
}

function clearTable(target: StorageCleanupTarget | undefined) {
  if (!target) return;
  requestCleanup([target]);
}

function closeConfirm() {
  if (cleaning.value) return;
  pendingTargets.value = null;
}

function summarizeResult(result: StorageCleanupResult, targets: StorageCleanupTarget[]): string {
  const parts: string[] = [];
  if (targets.includes("requestLogs")) {
    parts.push(`请求日志 ${result.clearedRequestLogs.toLocaleString()} 条`);
  }
  if (targets.includes("auditLogs")) {
    parts.push(`操作记录 ${result.clearedAuditLogs.toLocaleString()} 条`);
  }
  if (targets.includes("ipGeoCache")) {
    parts.push(`IP 归属地缓存 ${result.clearedIpGeo.toLocaleString()} 条`);
  }
  if (targets.includes("subscriptionSnapshots")) {
    parts.push(`订阅快照 ${result.clearedSnapshots.toLocaleString()} 条`);
  }
  if (targets.includes("responseCache")) {
    parts.push(`结果缓存 ${result.purgedCacheEntries.toLocaleString()} 条`);
  }
  const reclaimed =
    result.reclaimedBytes > 0 ? `，回收空间 ${formatBytes(result.reclaimedBytes)}` : "";
  return `已清理 ${parts.join("、")}${reclaimed}`;
}

async function confirmCleanup() {
  const targets = pendingTargets.value;
  if (!targets || cleaning.value) return;
  cleaning.value = true;
  try {
    const result = await api.cleanupStorage(targets);
    overview.value = result.storage;
    pendingTargets.value = null;
    emit("notify", summarizeResult(result, targets), "ok");
    emit("cleaned");
  } catch (err) {
    emit("notify", `清理失败：${err instanceof Error ? err.message : "未知错误"}`, "err");
  } finally {
    cleaning.value = false;
  }
}

onMounted(() => {
  void loadOverview();
});
</script>

<template>
  <section id="system-storage" class="st-card st-settings-section overflow-hidden lg:col-span-2">
    <header class="st-settings-section-head">
      <div class="min-w-0 flex-1">
        <div class="flex items-center justify-between gap-3">
          <div class="st-settings-head-main">
            <span class="st-head-icon st-head-icon--amber"><Database class="h-3.5 w-3.5" /></span>
            <h3>存储与数据</h3>
          </div>
          <UiButton :disabled="loading" @click="loadOverview" variant="quiet" size="sm" class="shrink-0">
            <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': loading }" />
            刷新
          </UiButton>
        </div>
      </div>
    </header>
    <div class="st-settings-section-body space-y-2.5">
      <p v-if="loadError" class="text-xs text-danger">
        加载存储信息失败：{{ loadError }}（可点击右上角刷新重试）
      </p>
      <div
        v-if="!overview && loading"
        class="flex items-center justify-center gap-2 py-8 text-xs text-ink-3"
      >
        <el-icon class="is-loading"><RefreshCw class="h-3.5 w-3.5" /></el-icon>
        正在读取存储占用信息...
      </div>

      <template v-if="overview">
        <div class="st-storage-kpi-grid grid grid-cols-2 gap-2.5 xl:grid-cols-4">
          <div class="rounded-field border border-line bg-soft px-3 py-2">
            <div class="flex items-baseline justify-between gap-2">
              <span class="text-[11px] tracking-[0.06em] text-ink-3">磁盘占用</span>
              <span class="mono text-[15px] font-semibold text-ink">{{ formatBytes(overview.diskBytes) }}</span>
            </div>
            <p class="mt-0.5 truncate text-[11px] leading-relaxed text-ink-3">
              <template v-if="overview.inMemory">内存数据库，不占用磁盘</template>
              <template v-else>
                主库 {{ formatBytes(overview.dbFileBytes) }} · WAL {{ formatBytes(overview.walBytes) }}
                <template v-if="overview.shmBytes > 0"> · SHM {{ formatBytes(overview.shmBytes) }}</template>
              </template>
            </p>
          </div>
          <div class="rounded-field border border-line bg-soft px-3 py-2">
            <div class="flex items-baseline justify-between gap-2">
              <span class="text-[11px] tracking-[0.06em] text-ink-3">数据库逻辑大小</span>
              <span class="mono text-[15px] font-semibold text-ink">{{ formatBytes(overview.logicalBytes) }}</span>
            </div>
            <p class="mt-0.5 truncate text-[11px] leading-relaxed text-ink-3">
              空闲 {{ formatBytes(overview.freeBytes) }} 可回收
            </p>
          </div>
          <div class="rounded-field border border-line bg-soft px-3 py-2">
            <div class="flex items-baseline justify-between gap-2">
              <span class="text-[11px] tracking-[0.06em] text-ink-3">请求日志</span>
              <span class="mono text-[15px] font-semibold text-ink">
                {{ overview.logStorage.totalLogs.toLocaleString() }}
                <span class="text-[11px] font-normal text-ink-3">条</span>
              </span>
            </div>
            <p v-if="overview.logStorage.oldestTs" class="mono mt-0.5 truncate text-[11px] leading-relaxed text-ink-3">
              {{ formatTime(overview.logStorage.oldestTs) }} ～ {{ overview.logStorage.newestTs ? formatTime(overview.logStorage.newestTs) : "—" }}
            </p>
            <p v-else class="mt-0.5 text-[11px] leading-relaxed text-ink-3">暂无请求日志</p>
          </div>
          <div class="rounded-field border border-line bg-soft px-3 py-2">
            <div class="flex items-baseline justify-between gap-2">
              <span class="text-[11px] tracking-[0.06em] text-ink-3">内存结果缓存</span>
              <span class="mono text-[15px] font-semibold text-ink">
                {{ overview.cacheEntries.toLocaleString() }}
                <span class="text-[11px] font-normal text-ink-3">条</span>
              </span>
            </div>
            <p class="mt-0.5 truncate text-[11px] leading-relaxed text-ink-3">
              {{ overview.cacheEnabled ? `上限 ${overview.cacheMaxEntries.toLocaleString()} 条` : "当前未启用" }}
            </p>
          </div>
        </div>

        <div
          class="flex flex-wrap items-center gap-x-4 gap-y-1.5 rounded-field border border-line bg-soft px-3 py-2 text-[11px] text-ink-3"
        >
          <span>
            日志保留 <strong class="mono text-ink">{{ overview.logStorage.retentionDays }}</strong> 天 · 最多
            <strong class="mono text-ink">{{ overview.logStorage.maxRows.toLocaleString() }}</strong> 条
          </span>
          <span>每 {{ formatInterval(overview.logStorage.cleanupIntervalSec) }}自动清理</span>
          <span
            v-if="overview.logStorage.expiredLogs + overview.logStorage.overLimitLogs > 0"
            class="font-medium text-warn"
          >
            待清理 {{ (overview.logStorage.expiredLogs + overview.logStorage.overLimitLogs).toLocaleString() }} 条
          </span>
          <span v-if="overview.inMemory" class="font-medium text-warn">当前为内存数据库</span>
        </div>

        <DataTable
          class="rounded-field border border-line"
          :columns="storageColumns"
          :rows="storageRows"
          :row-key="(row) => row.key"
          label="存储明细"
        >
          <template #cell-item="{ row: table }">
            <div class="flex flex-wrap items-baseline gap-x-2 text-[12px] text-ink">
              <span>{{ table.meta.label }}</span>
              <span class="st-storage-hint text-[11px] text-ink-3">{{ table.meta.hint }}</span>
            </div>
          </template>
          <template #cell-rows="{ row: table }">{{ table.rows.toLocaleString() }}</template>
          <template #cell-bytes="{ row: table }">
            {{ table.bytes != null ? formatBytes(table.bytes) : "—" }}
          </template>
          <template #cell-actions="{ row: table }">
            <UiButton
              v-if="table.key === 'response_cache'"
              :disabled="cleaning || (overview?.cacheEntries ?? 0) === 0"
              @click="requestCleanup(['responseCache'])"
              variant="danger-quiet"
              size="sm"
            >
              清空
            </UiButton>
            <UiButton
              v-else-if="table.meta.target"
              :disabled="cleaning || table.rows === 0"
              @click="clearTable(table.meta.target)"
              variant="danger-quiet"
              size="sm"
            >
              清空
            </UiButton>
            <span v-else class="text-[11px] text-ink-3">保留</span>
          </template>
          <template #mobile="{ row: table }">
            <MobileCard compact>
              <template #title>
                <span class="min-w-0 break-words">{{ table.meta.label }}</span>
              </template>
              <template #aside>
                <UiButton
                  v-if="table.key === 'response_cache'"
                  :disabled="cleaning || (overview?.cacheEntries ?? 0) === 0"
                  @click="requestCleanup(['responseCache'])"
                  variant="danger-quiet"
                  size="sm"
                  class="shrink-0"
                >
                  清空
                </UiButton>
                <UiButton
                  v-else-if="table.meta.target"
                  :disabled="cleaning || table.rows === 0"
                  @click="clearTable(table.meta.target)"
                  variant="danger-quiet"
                  size="sm"
                  class="shrink-0"
                >
                  清空
                </UiButton>
                <span v-else class="text-[11.5px] text-ink-3">保留</span>
              </template>
              <template #subtitle>{{ table.meta.hint }}</template>
              <div class="st-mcard-meta">
                <div class="st-mcard-meta__item">
                  <span class="st-mcard-meta__label">条数</span>
                  <span class="st-mcard-meta__value mono">{{ table.rows.toLocaleString() }}</span>
                </div>
                <div class="st-mcard-meta__item">
                  <span class="st-mcard-meta__label">占用空间</span>
                  <span class="st-mcard-meta__value mono">{{ table.bytes != null ? formatBytes(table.bytes) : "—" }}</span>
                </div>
              </div>
            </MobileCard>
          </template>
        </DataTable>

        <div class="flex flex-wrap items-center justify-between gap-3">
          <p class="st-hint !mt-0">
            清理后会自动压缩数据库；黑名单、后端、系统设置和登录令牌会保留。
          </p>
          <UiButton
            :disabled="cleaning || !hasClearableData"
            @click="requestAllCleanup"
            variant="danger-quiet"
            size="sm"
            class="shrink-0"
          >
            <Trash2 class="h-3.5 w-3.5" />
            清理全部日志、快照与缓存
          </UiButton>
        </div>
      </template>
    </div>
  </section>

  <ConfirmDialog
    :open="pendingTargets !== null"
    :title="confirmTitle"
    :message="confirmMessage"
    confirm-label="确认清理"
    :loading="cleaning"
    tone="danger"
    @update:open="(value) => !value && closeConfirm()"
    @confirm="confirmCleanup"
  />
</template>
