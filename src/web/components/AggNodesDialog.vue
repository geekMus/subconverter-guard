<script setup lang="ts">
import { t } from "@shared/i18n";
import type {
  AggFacetItem,
  AggNodeItem,
  AggRegionFacetItem,
  AggSourceFacetItem,
} from "@shared/types";
import { Check, Copy, RefreshCw, Search, Server } from "lucide-vue-next";
import { computed, ref, watch } from "vue";
import { api } from "../api";
import { copyToClipboard } from "../clipboard";
import { useCopyFeedback } from "../composables/useCopyFeedback";
import { formatFullTime } from "../format";
import EmptyState from "./ui/EmptyState.vue";
import UiButton from "./ui/UiButton.vue";
import UiDialog from "./ui/UiDialog.vue";
import UiPagination from "./ui/UiPagination.vue";
import UiSelect from "./ui/UiSelect.vue";
import UiSwitch from "./ui/UiSwitch.vue";

const props = withDefaults(
  defineProps<{
    open: boolean;
    mode: "source" | "profile";
    targetId: number | null;
    title: string;
    initialRegion?: string;
  }>(),
  { initialRegion: "" },
);

const emit = defineEmits<{
  "update:open": [open: boolean];
  notify: [msg: string, tone?: "ok" | "err"];
}>();

const { isCopied, markCopied } = useCopyFeedback();

const loading = ref(false);
const error = ref("");
const nodes = ref<AggNodeItem[]>([]);
const protocols = ref<AggFacetItem[]>([]);
const regions = ref<AggRegionFacetItem[]>([]);
const sources = ref<AggSourceFacetItem[]>([]);

const sourceMeta = ref({
  format: "",
  lastFetchAt: null as number | null,
  total: 0,
  supportedCount: 0,
  infoCount: 0,
});
const profileMeta = ref({
  totalRaw: 0,
  total: 0,
  filteredOutCount: 0,
  dedupedCount: 0,
});

const search = ref("");
const selectedRegion = ref("");
const selectedProtocol = ref("");
const selectedSourceId = ref("");
const hideInfo = ref(false);
const onlyUnsupported = ref(false);
const page = ref(1);
const pageSize = ref(50);

let loadSeq = 0;

function resetFilters() {
  search.value = "";
  selectedRegion.value = props.initialRegion || "";
  selectedProtocol.value = "";
  selectedSourceId.value = "";
  hideInfo.value = false;
  onlyUnsupported.value = false;
  page.value = 1;
}

async function load() {
  const id = props.targetId;
  if (!props.open || id == null) return;
  const seq = ++loadSeq;
  loading.value = true;
  error.value = "";
  try {
    if (props.mode === "source") {
      const res = await api.aggSourceNodes(id);
      if (seq !== loadSeq) return;
      nodes.value = res.nodes;
      protocols.value = res.protocols;
      regions.value = res.regions;
      sources.value = [];
      sourceMeta.value = {
        format: res.format,
        lastFetchAt: res.lastFetchAt,
        total: res.total,
        supportedCount: res.supportedCount,
        infoCount: res.infoCount,
      };
    } else {
      const res = await api.aggProfileNodes(id);
      if (seq !== loadSeq) return;
      nodes.value = res.nodes;
      protocols.value = res.protocols;
      regions.value = res.regions;
      sources.value = res.sources;
      profileMeta.value = {
        totalRaw: res.totalRaw,
        total: res.total,
        filteredOutCount: res.filteredOutCount,
        dedupedCount: res.dedupedCount,
      };
    }
  } catch (err) {
    if (seq !== loadSeq) return;
    error.value = err instanceof Error ? err.message : t("加载节点列表失败");
    nodes.value = [];
  } finally {
    if (seq === loadSeq) loading.value = false;
  }
}

watch(
  () => [props.open, props.mode, props.targetId, props.initialRegion] as const,
  ([open]) => {
    if (open) {
      resetFilters();
      void load();
    }
  },
);

watch([search, selectedRegion, selectedProtocol, selectedSourceId, hideInfo, onlyUnsupported], () => {
  page.value = 1;
});

const protocolOptions = computed(() => [
  { value: "", label: t("全部协议") },
  ...protocols.value.map((item) => ({
    value: item.name,
    label: `${item.name.toUpperCase()} (${item.count})`,
  })),
]);

const sourceOptions = computed(() => [
  { value: "", label: t("全部订阅源") },
  ...sources.value.map((item) => ({
    value: String(item.id),
    label: `${item.name} (${item.count})`,
  })),
]);

const filteredNodes = computed(() => {
  const q = search.value.trim().toLowerCase();
  const region = selectedRegion.value;
  const proto = selectedProtocol.value;
  const sid = selectedSourceId.value ? Number(selectedSourceId.value) : 0;
  return nodes.value.filter((node) => {
    if (region && node.region !== region) return false;
    if (proto && node.protocol !== proto) return false;
    if (sid > 0 && node.sourceId !== sid) return false;
    if (hideInfo.value && node.isInfoNode) return false;
    if (onlyUnsupported.value && node.clashSupported) return false;
    if (!q) return true;
    return (
      node.name.toLowerCase().includes(q) ||
      node.server.toLowerCase().includes(q) ||
      node.protocol.toLowerCase().includes(q) ||
      node.region.toLowerCase().includes(q) ||
      (node.sourceName && node.sourceName.toLowerCase().includes(q))
    );
  });
});

const pagedNodes = computed(() => {
  const start = (page.value - 1) * pageSize.value;
  return filteredNodes.value.slice(start, start + pageSize.value);
});

const hasActiveFilter = computed(
  () =>
    Boolean(search.value.trim()) ||
    Boolean(selectedRegion.value) ||
    Boolean(selectedProtocol.value) ||
    Boolean(selectedSourceId.value) ||
    hideInfo.value ||
    onlyUnsupported.value,
);

const dialogDescription = computed(() => {
  if (props.mode === "source") {
    const updated = sourceMeta.value.lastFetchAt
      ? t("最近抓取：{time}", { time: formatFullTime(sourceMeta.value.lastFetchAt) })
      : t("尚未抓取");
    return sourceMeta.value.format ? `${sourceMeta.value.format.toUpperCase()} · ${updated}` : updated;
  }
  return t("展示经过过滤、去重与命名后的最终输出节点（已隐藏凭证信息）");
});

function protocolPillClass(protocol: string): string {
  switch (protocol.toLowerCase()) {
    case "vless":
      return "st-pill--accent";
    case "trojan":
      return "st-pill--ok";
    case "hysteria2":
    case "hy2":
    case "tuic":
      return "st-pill--warn";
    case "ss":
    case "ssr":
      return "";
    default:
      return "";
  }
}

function endpointText(node: AggNodeItem): string {
  if (!node.server) return "—";
  if (node.port == null) return node.server;
  return node.server.includes(":") && !node.server.startsWith("[")
    ? `[${node.server}]:${node.port}`
    : `${node.server}:${node.port}`;
}

async function copyNode(node: AggNodeItem) {
  const text = `${node.name} (${endpointText(node)})`;
  try {
    await copyToClipboard(text);
    markCopied(`agg-node:${node.index}`);
    emit("notify", t("已复制节点信息"), "ok");
  } catch {
    emit("notify", t("复制失败，请手动复制"), "err");
  }
}
</script>

<template>
  <UiDialog
    :open="open"
    :title="title"
    :description="dialogDescription"
    size="xl"
    @update:open="emit('update:open', $event)"
  >
    <div class="st-nodes-dialog">
      <!-- Compact summary strip -->
      <div class="st-nodes-stats">
        <template v-if="mode === 'source'">
          <span class="st-nodes-stat">
            <span class="st-nodes-stat-label">{{ t("总节点") }}</span>
            <strong class="mono">{{ sourceMeta.total }}</strong>
          </span>
          <span class="st-nodes-stat">
            <span class="st-nodes-stat-label">{{ t("Clash 支持") }}</span>
            <strong class="mono text-ok">{{ sourceMeta.supportedCount }}</strong>
          </span>
          <span v-if="sourceMeta.infoCount > 0" class="st-nodes-stat">
            <span class="st-nodes-stat-label">{{ t("信息节点") }}</span>
            <strong class="mono text-warn">{{ sourceMeta.infoCount }}</strong>
          </span>
          <span v-if="sourceMeta.total - sourceMeta.supportedCount > 0" class="st-nodes-stat">
            <span class="st-nodes-stat-label">{{ t("未支持") }}</span>
            <strong class="mono text-danger">{{ sourceMeta.total - sourceMeta.supportedCount }}</strong>
          </span>
        </template>
        <template v-else>
          <span class="st-nodes-stat">
            <span class="st-nodes-stat-label">{{ t("输出节点") }}</span>
            <strong class="mono text-ok">{{ profileMeta.total }}</strong>
          </span>
          <span class="st-nodes-stat">
            <span class="st-nodes-stat-label">{{ t("原始节点") }}</span>
            <strong class="mono">{{ profileMeta.totalRaw }}</strong>
          </span>
          <span v-if="profileMeta.filteredOutCount > 0" class="st-nodes-stat">
            <span class="st-nodes-stat-label">{{ t("已过滤") }}</span>
            <strong class="mono">{{ profileMeta.filteredOutCount }}</strong>
          </span>
          <span v-if="profileMeta.dedupedCount > 0" class="st-nodes-stat">
            <span class="st-nodes-stat-label">{{ t("已去重") }}</span>
            <strong class="mono text-brand-text">{{ profileMeta.dedupedCount }}</strong>
          </span>
        </template>
        <span v-if="hasActiveFilter" class="st-nodes-stat ml-auto">
          <span class="st-nodes-stat-label">{{ t("匹配") }}</span>
          <strong class="mono text-brand-text">{{ filteredNodes.length }}</strong>
        </span>
      </div>

      <!-- Filter controls -->
      <div class="st-nodes-filters">
        <div class="min-w-[200px] flex-1">
          <el-input
            v-model="search"
            clearable
            :placeholder="t('搜索节点名称、地址或协议')"
            :aria-label="t('搜索节点')"
          >
            <template #prefix>
              <Search class="h-3.5 w-3.5 text-ink-3" />
            </template>
          </el-input>
        </div>
        <div class="w-full sm:w-[160px]">
          <UiSelect
            v-model="selectedProtocol"
            :options="protocolOptions"
            :aria-label="t('筛选协议')"
          />
        </div>
        <div v-if="mode === 'profile' && sources.length > 1" class="w-full sm:w-[180px]">
          <UiSelect
            v-model="selectedSourceId"
            :options="sourceOptions"
            :aria-label="t('筛选订阅源')"
          />
        </div>
        <div v-if="mode === 'source'" class="flex flex-wrap items-center gap-3 text-xs text-ink-2">
          <label class="flex cursor-pointer items-center gap-1.5 whitespace-nowrap">
            <UiSwitch v-model="hideInfo" :label="t('隐藏信息节点')" />
            <span>{{ t("隐藏信息节点") }}</span>
          </label>
          <label
            v-if="sourceMeta.total - sourceMeta.supportedCount > 0"
            class="flex cursor-pointer items-center gap-1.5 whitespace-nowrap"
          >
            <UiSwitch v-model="onlyUnsupported" :label="t('仅看未支持')" />
            <span>{{ t("仅看未支持") }}</span>
          </label>
        </div>
      </div>

      <!-- Region chips -->
      <div v-if="regions.length > 0" class="st-nodes-regions" role="tablist" :aria-label="t('按地区筛选')">
        <button
          type="button"
          class="st-nodes-chip"
          :class="{ 'is-active': selectedRegion === '' }"
          @click="selectedRegion = ''"
        >
          {{ t("全部地区") }}
          <span class="mono">{{ nodes.length }}</span>
        </button>
        <button
          v-for="region in regions"
          :key="region.name"
          type="button"
          class="st-nodes-chip"
          :class="{ 'is-active': selectedRegion === region.name }"
          @click="selectedRegion = selectedRegion === region.name ? '' : region.name"
        >
          {{ region.name }}
          <span class="mono">{{ region.count }}</span>
        </button>
      </div>

      <!-- Body -->
      <div v-if="loading" class="st-nodes-state">
        <RefreshCw class="h-4 w-4 animate-spin text-ink-3" />
        <span>{{ t("正在加载节点...") }}</span>
      </div>
      <div v-else-if="error" class="st-nodes-state text-danger">
        <span>{{ error }}</span>
        <UiButton variant="quiet" size="sm" @click="load">{{ t("重试") }}</UiButton>
      </div>
      <EmptyState
        v-else-if="filteredNodes.length === 0"
        :icon="Server"
        :title="nodes.length === 0 ? t('暂无可用节点') : t('没有匹配的节点')"
        :description="nodes.length === 0 ? t('请先刷新订阅源后再查看。') : t('尝试清空搜索词或切换筛选条件。')"
      >
        <template v-if="hasActiveFilter" #action>
          <UiButton variant="quiet" size="sm" @click="resetFilters">{{ t("重置筛选") }}</UiButton>
        </template>
      </EmptyState>
      <template v-else>
        <!-- Desktop table -->
        <div class="st-nodes-table-wrap hidden sm:block">
          <table class="st-table st-nodes-table w-full">
            <thead>
              <tr>
                <th class="w-12 text-right">#</th>
                <th class="w-32">{{ t("地区") }}</th>
                <th>{{ t("节点名称") }}</th>
                <th class="w-24">{{ t("协议") }}</th>
                <th class="w-52">{{ t("服务器") }}</th>
                <th class="w-28">{{ t("传输 / 安全") }}</th>
                <th v-if="mode === 'profile'" class="w-32">{{ t("来源") }}</th>
                <th class="w-16 text-right">{{ t("操作") }}</th>
              </tr>
            </thead>
            <tbody>
              <tr
                v-for="node in pagedNodes"
                :key="node.index"
                class="st-table__row"
                :class="{ 'opacity-65': node.isInfoNode || !node.clashSupported }"
              >
                <td class="mono text-right text-[11px] text-ink-3">{{ node.index }}</td>
                <td class="whitespace-nowrap text-[12px] text-ink-2">{{ node.region }}</td>
                <td class="min-w-0">
                  <div class="flex items-center gap-1.5 min-w-0">
                    <span class="truncate font-medium text-ink" :title="node.name">{{ node.name }}</span>
                    <el-tag v-if="node.isInfoNode" class="st-pill st-pill--compact st-pill--warn shrink-0">{{ t("信息") }}</el-tag>
                    <el-tag v-if="!node.clashSupported" class="st-pill st-pill--compact st-pill--danger shrink-0">{{ t("未支持") }}</el-tag>
                  </div>
                </td>
                <td>
                  <el-tag class="st-pill st-pill--compact mono uppercase" :class="protocolPillClass(node.protocol)">
                    {{ node.protocol }}
                  </el-tag>
                </td>
                <td class="mono max-w-[220px] truncate text-[12px] text-ink-2" :title="endpointText(node)">
                  {{ endpointText(node) }}
                </td>
                <td>
                  <div class="flex flex-wrap items-center gap-1">
                    <el-tag v-if="node.network" class="st-pill st-pill--compact mono uppercase">{{ node.network }}</el-tag>
                    <el-tag v-if="node.tls" class="st-pill st-pill--compact st-pill--ok">TLS</el-tag>
                    <span v-if="!node.network && !node.tls" class="text-[11px] text-ink-3">—</span>
                  </div>
                </td>
                <td v-if="mode === 'profile'" class="max-w-[140px] truncate text-[12px] text-ink-2" :title="node.sourceName">
                  {{ node.sourceName }}
                </td>
                <td class="text-right">
                  <el-button
                    text
                    class="st-el-icon-btn st-el-icon-btn--sm"
                    :title="isCopied(`agg-node:${node.index}`) ? t('已复制') : t('复制节点信息')"
                    :aria-label="isCopied(`agg-node:${node.index}`) ? t('已复制') : t('复制节点信息')"
                    @click="copyNode(node)"
                  >
                    <Check v-if="isCopied(`agg-node:${node.index}`)" class="h-3.5 w-3.5 text-ok" />
                    <Copy v-else class="h-3.5 w-3.5" />
                  </el-button>
                </td>
              </tr>
            </tbody>
          </table>
        </div>

        <!-- Mobile borderless divider list -->
        <div class="st-nodes-mobile sm:hidden">
          <div
            v-for="node in pagedNodes"
            :key="node.index"
            class="st-nodes-mobile-row"
            :class="{ 'opacity-65': node.isInfoNode || !node.clashSupported }"
          >
            <div class="min-w-0 flex-1">
              <div class="flex items-start justify-between gap-2">
                <p class="break-words text-[13px] font-medium leading-snug text-ink">{{ node.name }}</p>
                <span class="mono shrink-0 text-[11px] text-ink-3">#{{ node.index }}</span>
              </div>
              <p class="mono mt-1 break-all text-[11.5px] text-ink-3">{{ endpointText(node) }}</p>
              <div class="mt-1.5 flex flex-wrap items-center gap-1.5">
                <span class="text-[11px] text-ink-2">{{ node.region }}</span>
                <el-tag class="st-pill st-pill--compact mono uppercase" :class="protocolPillClass(node.protocol)">
                  {{ node.protocol }}
                </el-tag>
                <el-tag v-if="node.network" class="st-pill st-pill--compact mono uppercase">{{ node.network }}</el-tag>
                <el-tag v-if="node.tls" class="st-pill st-pill--compact st-pill--ok">TLS</el-tag>
                <el-tag v-if="node.isInfoNode" class="st-pill st-pill--compact st-pill--warn">{{ t("信息") }}</el-tag>
                <el-tag v-if="!node.clashSupported" class="st-pill st-pill--compact st-pill--danger">{{ t("未支持") }}</el-tag>
                <span v-if="mode === 'profile' && node.sourceName" class="text-[11px] text-ink-3">· {{ node.sourceName }}</span>
              </div>
            </div>
            <el-button
              text
              class="st-el-icon-btn shrink-0"
              :title="isCopied(`agg-node:${node.index}`) ? t('已复制') : t('复制节点信息')"
              :aria-label="isCopied(`agg-node:${node.index}`) ? t('已复制') : t('复制节点信息')"
              @click="copyNode(node)"
            >
              <Check v-if="isCopied(`agg-node:${node.index}`)" class="h-4 w-4 text-ok" />
              <Copy v-else class="h-4 w-4" />
            </el-button>
          </div>
        </div>

        <div class="st-nodes-pagination">
          <UiPagination
            v-model:page="page"
            v-model:page-size="pageSize"
            :total="filteredNodes.length"
          />
        </div>
      </template>
    </div>

    <template #footer>
      <UiButton variant="quiet" size="sm" :disabled="loading" @click="load">
        <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': loading }" />
        {{ t("刷新") }}
      </UiButton>
      <UiButton variant="quiet" size="sm" @click="emit('update:open', false)">{{ t("关闭") }}</UiButton>
    </template>
  </UiDialog>
</template>

<style scoped>
.st-nodes-dialog {
  display: flex;
  flex-direction: column;
  gap: 12px;
  min-width: 0;
}
.st-nodes-stats {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px 16px;
  padding: 10px 12px;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg-soft);
  font-size: 12px;
}
.st-nodes-stat {
  display: inline-flex;
  align-items: baseline;
  gap: 6px;
}
.st-nodes-stat-label {
  color: var(--st-ink-3);
  font-size: 11.5px;
}
.st-nodes-filters {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
}
.st-nodes-regions {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
  max-height: 92px;
  overflow-y: auto;
}
.st-nodes-chip {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 28px;
  padding: 0 10px;
  border: 1px solid var(--st-line);
  border-radius: 999px;
  background: var(--st-bg);
  color: var(--st-ink-2);
  font-size: 11.5px;
  font-weight: 500;
  cursor: pointer;
  transition:
    border-color var(--st-t-fast) var(--st-ease),
    background-color var(--st-t-fast) var(--st-ease),
    color var(--st-t-fast) var(--st-ease);
}
.st-nodes-chip span {
  color: var(--st-ink-3);
  font-size: 11px;
}
@media (hover: hover) and (pointer: fine) {
  .st-nodes-chip:hover {
    border-color: var(--st-line-2);
    background: var(--st-bg-soft);
  }
}
.st-nodes-chip.is-active {
  border-color: var(--st-brand-line);
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
  font-weight: 600;
}
.st-nodes-chip.is-active span {
  color: var(--st-brand-text);
}
.st-nodes-state {
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 8px;
  min-height: 220px;
  border: 1px dashed var(--st-line);
  border-radius: 10px;
  color: var(--st-ink-3);
  font-size: 12.5px;
}
.st-nodes-table-wrap {
  max-height: clamp(280px, 50dvh, 480px);
  overflow: auto;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg);
}
.st-nodes-table thead th {
  position: sticky;
  top: 0;
  z-index: 1;
  background: var(--st-bg-soft);
}
.st-nodes-mobile {
  max-height: clamp(280px, 54dvh, 460px);
  overflow-y: auto;
}
.st-nodes-mobile-row {
  display: flex;
  align-items: flex-start;
  gap: 8px;
  padding: 10px 2px;
}
.st-nodes-mobile-row + .st-nodes-mobile-row {
  border-top: 1px solid var(--st-line);
}
.st-nodes-pagination {
  padding-top: 4px;
}
</style>
