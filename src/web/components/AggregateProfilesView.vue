<script setup lang="ts">
import { t } from "@shared/i18n";
import type {
  AggNodeSort,
  AggOutputFormat,
  AggProfileInput,
  AggProfilePreviewResponse,
  AggProfileView,
  AggSourceView,
} from "@shared/types";
import {
  Check,
  ChevronDown,
  CircleAlert,
  Copy,
  Layers,
  Pencil,
  Plus,
  RefreshCw,
  RotateCcw,
  Search,
  Server,
  Trash2,
} from "lucide-vue-next";
import { computed, onBeforeUnmount, onMounted, reactive, ref, watch } from "vue";
import { api } from "../api";
import { copyToClipboard } from "../clipboard";
import { useCopyFeedback } from "../composables/useCopyFeedback";
import { formatFullTime } from "../format";
import AggNodesDialog from "./AggNodesDialog.vue";
import ConfirmDialog from "./ui/ConfirmDialog.vue";
import EmptyState from "./ui/EmptyState.vue";
import UiButton from "./ui/UiButton.vue";
import UiCollapse from "./ui/UiCollapse.vue";
import UiDialog from "./ui/UiDialog.vue";
import UiPageLoading from "./ui/UiPageLoading.vue";
import UiSegmented from "./ui/UiSegmented.vue";
import UiSelect from "./ui/UiSelect.vue";
import UiSwitch from "./ui/UiSwitch.vue";

const emit = defineEmits<{
  notify: [msg: string, tone?: "ok" | "err"];
  openPublicSettings: [section?: "services" | "shortlink"];
}>();

const { isCopied, markCopied } = useCopyFeedback();

const profiles = ref<AggProfileView[]>([]);
const sources = ref<AggSourceView[]>([]);
const publicAggregationEnabled = ref(true);
const publicBaseUrl = ref("");
const loading = ref(true);
const ready = ref(false);
const refreshing = ref(false);

const refreshingProfileIds = reactive(new Set<number>());
const togglingProfileIds = reactive(new Set<number>());
const profileFormatMap = reactive<Record<number, AggOutputFormat>>({});

const search = ref("");
const statusFilter = ref("all");

const formOpen = ref(false);
const editing = ref<AggProfileView | null>(null);
const form = reactive({
  name: "",
  description: "",
  sourceIds: [] as number[],
  includeKeywords: "",
  excludeKeywords: "",
  regionGroups: true,
  prefixSourceName: false,
  dedupNodes: false,
  nodeSort: "default" as AggNodeSort,
  enabled: true,
});
const formError = ref("");
const saving = ref(false);

// Live preview inside create/edit dialog
const previewLoading = ref(false);
const previewData = ref<AggProfilePreviewResponse | null>(null);
const previewNodesOpen = ref(false);
let previewTimer: ReturnType<typeof setTimeout> | null = null;
let previewSeq = 0;

const nodesDialog = reactive({
  open: false,
  profileId: null as number | null,
  title: "",
  initialRegion: "",
});

const pendingAction = ref<{ kind: "delete" | "reset"; profile: AggProfileView } | null>(null);
const confirming = ref(false);

const sourceMap = computed(() => new Map(sources.value.map((source) => [source.id, source])));

const summary = computed(() => {
  const uniqueSources = new Set<number>();
  for (const profile of profiles.value) {
    if (profile.enabled) {
      for (const sid of profile.sourceIds) {
        if (sourceMap.value.has(sid)) uniqueSources.add(sid);
      }
    }
  }
  return {
    total: profiles.value.length,
    enabled: profiles.value.filter((item) => item.enabled).length,
    nodes: profiles.value.reduce((sum, item) => sum + (item.enabled ? item.nodeCount : 0), 0),
    sources: uniqueSources.size,
    access: profiles.value.reduce((sum, item) => sum + item.accessCount, 0),
  };
});

const statusOptions = computed(() => [
  { label: t("全部"), value: "all" },
  { label: t("启用中"), value: "enabled" },
  { label: t("已停用"), value: "disabled" },
]);

const formatOptions = computed(() => [
  { label: "Clash", value: "clash" },
  { label: "Base64", value: "base64" },
  { label: "URI", value: "uri" },
]);

const sortOptions = computed(() => [
  { value: "default", label: t("按源顺序") },
  { value: "region", label: t("按地区排序") },
  { value: "name", label: t("按名称排序") },
]);

const filteredProfiles = computed(() => {
  const q = search.value.trim().toLowerCase();
  return profiles.value.filter((profile) => {
    if (statusFilter.value === "enabled" && !profile.enabled) return false;
    if (statusFilter.value === "disabled" && profile.enabled) return false;
    if (!q) return true;
    return (
      profile.name.toLowerCase().includes(q) ||
      profile.description.toLowerCase().includes(q) ||
      profile.sourceIds.some((id) => sourceMap.value.get(id)?.name.toLowerCase().includes(q))
    );
  });
});

const normalizedBaseUrl = computed(() => publicBaseUrl.value.trim().replace(/\/+$/, ""));

const pendingTitle = computed(() =>
  pendingAction.value?.kind === "reset" ? t("重置订阅链接") : t("删除聚合分组"),
);
const pendingMessage = computed(() => {
  const action = pendingAction.value;
  if (!action) return "";
  if (action.kind === "reset") {
    return t("重置后「{name}」的旧订阅链接立即失效，客户端需更换新链接。", {
      name: action.profile.name,
    });
  }
  return t("确认删除聚合分组「{name}」吗？订阅源不会被删除。", {
    name: action.profile.name,
  });
});
const pendingConfirmLabel = computed(() =>
  pendingAction.value?.kind === "reset" ? t("重置链接") : t("删除分组"),
);

async function load() {
  loading.value = true;
  try {
    const [profileRes, sourceRes, settings] = await Promise.all([
      api.aggProfiles(),
      api.aggSources(),
      api.getSettings().catch(() => null),
    ]);
    profiles.value = profileRes.items;
    sources.value = sourceRes.items;
    if (settings) {
      publicAggregationEnabled.value = settings.publicAggregationEnabled !== false;
      publicBaseUrl.value = settings.publicBaseUrl || "";
    }
  } catch (err) {
    emit(
      "notify",
      t("加载聚合分组失败：{reason}", {
        reason: err instanceof Error ? err.message : t("未知错误"),
      }),
      "err",
    );
  } finally {
    loading.value = false;
    ready.value = true;
  }
}

async function reload() {
  if (refreshing.value) return;
  refreshing.value = true;
  try {
    await load();
  } finally {
    refreshing.value = false;
  }
}

function getProfileFormat(id: number): AggOutputFormat {
  return profileFormatMap[id] ?? "clash";
}

function setProfileFormat(id: number, value: string | number) {
  const fmt = String(value);
  profileFormatMap[id] = fmt === "base64" || fmt === "uri" ? fmt : "clash";
}

function buildProfileLink(profile: AggProfileView): string {
  const fmt = getProfileFormat(profile.id);
  const path = fmt === "clash" ? profile.link : `${profile.link}?format=${fmt}`;
  return normalizedBaseUrl.value ? `${normalizedBaseUrl.value}${path}` : path;
}

function linkedSources(profile: AggProfileView): AggSourceView[] {
  return profile.sourceIds
    .map((id) => sourceMap.value.get(id))
    .filter((source): source is AggSourceView => Boolean(source));
}

function sourceMissingCount(profile: AggProfileView): number {
  return profile.sourceIds.filter((id) => !sourceMap.value.has(id)).length;
}

function sourceDotClass(source: AggSourceView): string {
  if (!source.enabled) return "bg-ink-3";
  if (source.lastStatus === "error") return "bg-danger";
  if (source.lastStatus === "ok") return "bg-ok";
  return "bg-warn";
}

function nodeSortLabel(sort: AggNodeSort): string {
  if (sort === "region") return t("按地区排序");
  if (sort === "name") return t("按名称排序");
  return "";
}

function openNodes(profile: AggProfileView, initialRegion = "") {
  nodesDialog.profileId = profile.id;
  nodesDialog.title = t("输出节点 · {name}", { name: profile.name });
  nodesDialog.initialRegion = initialRegion;
  nodesDialog.open = true;
}

async function toggleEnabled(profile: AggProfileView, nextEnabled: boolean) {
  if (togglingProfileIds.has(profile.id)) return;
  togglingProfileIds.add(profile.id);
  try {
    const updated = await api.updateAggProfile(profile.id, { enabled: nextEnabled });
    profiles.value = profiles.value.map((item) => (item.id === updated.id ? updated : item));
    emit(
      "notify",
      nextEnabled
        ? t("已启用分组「{name}」", { name: updated.name })
        : t("已停用分组「{name}」", { name: updated.name }),
      "ok",
    );
  } catch (err) {
    emit(
      "notify",
      t("更新分组状态失败：{reason}", {
        reason: err instanceof Error ? err.message : t("未知错误"),
      }),
      "err",
    );
  } finally {
    togglingProfileIds.delete(profile.id);
  }
}

async function refreshProfileSources(profile: AggProfileView) {
  if (refreshingProfileIds.has(profile.id)) return;
  const targetIds = profile.sourceIds.filter((id) => sourceMap.value.get(id)?.enabled);
  if (targetIds.length === 0) {
    emit("notify", t("该分组没有可刷新的启用订阅源"), "err");
    return;
  }
  refreshingProfileIds.add(profile.id);
  try {
    const res = await api.refreshAllAggSources(targetIds);
    sources.value = res.items;
    const profileRes = await api.aggProfiles();
    profiles.value = profileRes.items;
    emit(
      "notify",
      res.failed > 0
        ? t("已刷新「{name}」关联源：{ok} 成功，{failed} 失败", {
            name: profile.name,
            ok: res.refreshed,
            failed: res.failed,
          })
        : t("已并发刷新「{name}」关联源（{ok} 个）", {
            name: profile.name,
            ok: res.refreshed,
          }),
      res.failed > 0 ? "err" : "ok",
    );
  } catch (err) {
    emit(
      "notify",
      t("刷新关联源失败：{reason}", {
        reason: err instanceof Error ? err.message : t("未知错误"),
      }),
      "err",
    );
  } finally {
    refreshingProfileIds.delete(profile.id);
  }
}

function clearPreviewTimer() {
  if (previewTimer !== null) {
    clearTimeout(previewTimer);
    previewTimer = null;
  }
}

async function runPreview() {
  if (!formOpen.value) return;
  if (form.sourceIds.length === 0) {
    previewData.value = null;
    previewLoading.value = false;
    return;
  }
  const seq = ++previewSeq;
  previewLoading.value = true;
  try {
    const res = await api.previewAggProfile({
      sourceIds: [...form.sourceIds],
      includeKeywords: form.includeKeywords,
      excludeKeywords: form.excludeKeywords,
      regionGroups: form.regionGroups,
      prefixSourceName: form.prefixSourceName,
      dedupNodes: form.dedupNodes,
      nodeSort: form.nodeSort,
    });
    if (seq === previewSeq) previewData.value = res;
  } catch {
    if (seq === previewSeq) previewData.value = null;
  } finally {
    if (seq === previewSeq) previewLoading.value = false;
  }
}

function schedulePreview() {
  clearPreviewTimer();
  previewTimer = setTimeout(() => {
    void runPreview();
  }, 300);
}

watch(
  [
    () => form.sourceIds.join(","),
    () => form.includeKeywords,
    () => form.excludeKeywords,
    () => form.regionGroups,
    () => form.prefixSourceName,
    () => form.dedupNodes,
    () => form.nodeSort,
  ],
  () => {
    if (formOpen.value) schedulePreview();
  },
);

function openCreate() {
  editing.value = null;
  Object.assign(form, {
    name: "",
    description: "",
    sourceIds: sources.value.filter((source) => source.enabled).map((source) => source.id),
    includeKeywords: "",
    excludeKeywords: "",
    regionGroups: true,
    prefixSourceName: false,
    dedupNodes: false,
    nodeSort: "default",
    enabled: true,
  });
  formError.value = "";
  previewNodesOpen.value = false;
  previewData.value = null;
  formOpen.value = true;
  void runPreview();
}

function openEdit(profile: AggProfileView) {
  editing.value = profile;
  Object.assign(form, {
    name: profile.name,
    description: profile.description,
    sourceIds: [...profile.sourceIds],
    includeKeywords: profile.includeKeywords,
    excludeKeywords: profile.excludeKeywords,
    regionGroups: profile.regionGroups,
    prefixSourceName: profile.prefixSourceName,
    dedupNodes: profile.dedupNodes,
    nodeSort: profile.nodeSort || "default",
    enabled: profile.enabled,
  });
  formError.value = "";
  previewNodesOpen.value = false;
  previewData.value = null;
  formOpen.value = true;
  void runPreview();
}

function closeForm() {
  if (saving.value) return;
  clearPreviewTimer();
  formOpen.value = false;
}

function selectAllSources() {
  form.sourceIds = sources.value.map((source) => source.id);
}

function selectEnabledSources() {
  form.sourceIds = sources.value.filter((source) => source.enabled).map((source) => source.id);
}

function clearSources() {
  form.sourceIds = [];
}

async function submitForm() {
  if (saving.value) return;
  const name = form.name.trim();
  if (!name) {
    formError.value = t("请填写聚合分组名称");
    return;
  }
  const payload: AggProfileInput = {
    name,
    description: form.description.trim(),
    sourceIds: [...form.sourceIds],
    includeKeywords: form.includeKeywords,
    excludeKeywords: form.excludeKeywords,
    regionGroups: form.regionGroups,
    prefixSourceName: form.prefixSourceName,
    dedupNodes: form.dedupNodes,
    nodeSort: form.nodeSort,
    enabled: form.enabled,
  };
  saving.value = true;
  formError.value = "";
  try {
    const saved = editing.value
      ? await api.updateAggProfile(editing.value.id, payload)
      : await api.createAggProfile(payload);
    clearPreviewTimer();
    formOpen.value = false;
    emit(
      "notify",
      editing.value
        ? t("聚合分组「{name}」已更新", { name: saved.name })
        : t("聚合分组「{name}」已创建", { name: saved.name }),
      "ok",
    );
    await load();
  } catch (err) {
    formError.value = err instanceof Error ? err.message : t("保存聚合分组失败");
  } finally {
    saving.value = false;
  }
}

function copyKey(profile: AggProfileView): string {
  return `agg-profile:${profile.id}:${getProfileFormat(profile.id)}`;
}

async function copyLink(profile: AggProfileView) {
  const link = buildProfileLink(profile);
  try {
    await copyToClipboard(link);
    markCopied(copyKey(profile));
    emit("notify", t("已复制订阅链接"), "ok");
  } catch {
    emit("notify", t("复制失败，请手动复制"), "err");
  }
}

async function runPendingAction() {
  const action = pendingAction.value;
  if (!action || confirming.value) return;
  confirming.value = true;
  try {
    if (action.kind === "reset") {
      const updated = await api.resetAggProfileToken(action.profile.id);
      profiles.value = profiles.value.map((item) => (item.id === updated.id ? updated : item));
      emit("notify", t("已重置「{name}」的订阅链接", { name: updated.name }), "ok");
    } else {
      await api.deleteAggProfile(action.profile.id);
      profiles.value = profiles.value.filter((item) => item.id !== action.profile.id);
      emit("notify", t("已删除聚合分组「{name}」", { name: action.profile.name }), "ok");
    }
    pendingAction.value = null;
  } catch (err) {
    emit(
      "notify",
      t("{action}失败：{reason}", {
        action: action.kind === "reset" ? t("重置链接") : t("删除分组"),
        reason: err instanceof Error ? err.message : t("未知错误"),
      }),
      "err",
    );
  } finally {
    confirming.value = false;
  }
}

onMounted(() => {
  void load();
});

onBeforeUnmount(() => {
  clearPreviewTimer();
});
</script>

<template>
  <div class="st-page">
    <UiPageLoading v-if="!ready" :label="t('正在加载聚合分组...')" />
    <template v-else>
      <section class="st-card st-page-intro">
        <div class="st-card-head-main st-page-intro-main">
          <span class="st-head-icon st-head-icon--violet"><Layers class="h-3.5 w-3.5" /></span>
          <div class="min-w-0">
            <h2 class="st-card-title">{{ t("聚合分组") }}</h2>
            <p class="st-card-meta">
              {{ t("组合多个订阅源并自动过滤、去重、排序与分组，输出私有") }} <code class="st-code">/agg/&lt;token&gt;</code> {{ t("链接（支持 Clash / Base64 / URI）。") }}
            </p>
          </div>
        </div>
        <div class="st-page-intro-actions">
          <UiButton :disabled="refreshing" variant="quiet" size="sm" @click="reload">
            <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': refreshing }" />
            {{ t("刷新") }}
          </UiButton>
          <UiButton variant="primary" size="sm" @click="openCreate">
            <Plus class="h-3.5 w-3.5" />
            {{ t("新建聚合分组") }}
          </UiButton>
        </div>
      </section>

      <section v-if="!publicAggregationEnabled" class="st-service-banner" role="status">
        <div class="st-service-banner-main">
          <span class="st-head-icon st-head-icon--amber"><CircleAlert class="h-3.5 w-3.5" /></span>
          <div class="min-w-0">
            <h3 class="st-service-banner-title">{{ t("聚合订阅已关闭") }}</h3>
            <p class="st-service-banner-desc">
              {{ t("所有 /agg/<token> 公开链接当前返回 404，后台配置与统计仍保留。") }}
            </p>
          </div>
        </div>
        <UiButton variant="quiet" size="sm" @click="emit('openPublicSettings', 'services')">
          {{ t("查看公开服务配置") }}
        </UiButton>
      </section>

      <section class="st-card st-stats-card" :aria-label="t('聚合分组统计')">
        <div class="st-stats-grid">
          <div class="st-stat-cell">
            <p class="st-stat-label">{{ t("聚合分组") }}</p>
            <p class="st-stat-value">
              {{ summary.enabled }} <span class="st-stat-value__unit">/ {{ summary.total }}</span>
            </p>
            <p class="st-stat-meta">{{ t("已启用 / 总计") }}</p>
          </div>
          <div class="st-stat-cell">
            <p class="st-stat-label">{{ t("输出节点") }}</p>
            <p class="st-stat-value">{{ summary.nodes }}</p>
            <p class="st-stat-meta">{{ t("启用分组合计") }}</p>
          </div>
          <div class="st-stat-cell">
            <p class="st-stat-label">{{ t("关联订阅源") }}</p>
            <p class="st-stat-value">{{ summary.sources }}</p>
            <p class="st-stat-meta">{{ t("已去重统计") }}</p>
          </div>
          <div class="st-stat-cell">
            <p class="st-stat-label">{{ t("累计拉取") }}</p>
            <p class="st-stat-value">{{ summary.access }}</p>
            <p class="st-stat-meta">{{ t("客户端请求次数") }}</p>
          </div>
        </div>
      </section>

      <section v-if="profiles.length > 0" class="st-card st-toolbar-card">
        <div class="flex flex-wrap items-center gap-2.5">
          <div class="min-w-[200px] flex-1">
            <el-input
              v-model="search"
              clearable
              :placeholder="t('搜索分组名称、说明或关联源')"
              :aria-label="t('搜索聚合分组')"
            >
              <template #prefix>
                <Search class="h-3.5 w-3.5 text-ink-3" />
              </template>
            </el-input>
          </div>
          <div class="st-seg-scroll">
            <UiSegmented v-model="statusFilter" :options="statusOptions" />
          </div>
        </div>
      </section>

      <UiPageLoading v-if="loading && profiles.length === 0" :label="t('正在读取聚合分组...')" />
      <div v-else-if="profiles.length === 0" class="st-card">
        <EmptyState
          :icon="Layers"
          :title="t('还没有聚合分组')"
          :description="t('新建分组并选择订阅源，即可生成私有订阅链接。')"
        >
          <template #action>
            <UiButton variant="primary" size="sm" @click="openCreate">
              <Plus class="h-3.5 w-3.5" />
              {{ t("新建聚合分组") }}
            </UiButton>
          </template>
        </EmptyState>
      </div>
      <div v-else-if="filteredProfiles.length === 0" class="st-card">
        <EmptyState
          :icon="Search"
          :title="t('没有匹配的聚合分组')"
          :description="t('尝试清空搜索词或切换状态筛选。')"
        >
          <template #action>
            <UiButton variant="quiet" size="sm" @click="search = ''; statusFilter = 'all'">
              {{ t("重置筛选") }}
            </UiButton>
          </template>
        </EmptyState>
      </div>

      <div v-else class="st-auto-grid">
        <article
          v-for="profile in filteredProfiles"
          :key="profile.id"
          class="st-card flex flex-col p-4"
          :class="{ 'opacity-75': !profile.enabled }"
        >
          <div class="flex items-start justify-between gap-3">
            <div class="flex min-w-0 items-start gap-2.5">
              <span class="st-head-icon mt-0.5" :class="profile.enabled ? 'st-head-icon--violet' : 'st-head-icon--amber'">
                <Layers class="h-3.5 w-3.5" />
              </span>
              <div class="min-w-0">
                <h3 class="break-words font-display text-[0.98rem] font-semibold text-ink">{{ profile.name }}</h3>
                <p v-if="profile.description" class="mt-0.5 line-clamp-2 text-[11.5px] leading-relaxed text-ink-3">
                  {{ profile.description }}
                </p>
              </div>
            </div>
            <div class="flex shrink-0 items-center gap-2">
              <el-tag class="st-pill st-pill--dot" :class="profile.enabled ? 'st-pill--ok' : ''">
                {{ profile.enabled ? t("启用中") : t("已停用") }}
              </el-tag>
              <UiSwitch
                :model-value="profile.enabled"
                :disabled="togglingProfileIds.has(profile.id)"
                :label="profile.enabled ? t('停用分组') : t('启用分组')"
                @update:model-value="(val) => toggleEnabled(profile, Boolean(val))"
              />
            </div>
          </div>

          <!-- Linked sources with status dots -->
          <div class="mt-2.5 flex flex-wrap items-center gap-1.5">
            <span
              v-for="source in linkedSources(profile)"
              :key="source.id"
              class="inline-flex items-center gap-1.5 rounded-full border border-line bg-soft px-2 py-0.5 text-[11px] text-ink-2"
            >
              <span class="h-1.5 w-1.5 rounded-full" :class="sourceDotClass(source)" />
              {{ source.name }}
            </span>
            <el-tag v-if="sourceMissingCount(profile) > 0" class="st-pill st-pill--warn st-pill--compact">
              {{ t("缺失 {count} 个源", { count: sourceMissingCount(profile) }) }}
            </el-tag>
            <span v-if="profile.sourceIds.length === 0" class="text-[11px] text-warn">{{ t("尚未选择订阅源") }}</span>
          </div>

          <!-- Pipeline badges -->
          <div
            v-if="profile.prefixSourceName || profile.dedupNodes || nodeSortLabel(profile.nodeSort)"
            class="mt-2 flex flex-wrap items-center gap-1.5"
          >
            <el-tag v-if="profile.prefixSourceName" class="st-pill st-pill--compact">{{ t("源名前缀") }}</el-tag>
            <el-tag v-if="profile.dedupNodes" class="st-pill st-pill--compact st-pill--accent">{{ t("去重") }}</el-tag>
            <el-tag v-if="nodeSortLabel(profile.nodeSort)" class="st-pill st-pill--compact">{{ nodeSortLabel(profile.nodeSort) }}</el-tag>
          </div>

          <!-- Clickable region distribution chips -->
          <div class="mt-3 flex flex-wrap items-center gap-1.5 rounded-field border border-line bg-soft px-3 py-2.5 text-[11.5px]">
            <button
              type="button"
              class="font-semibold text-brand-text hover:underline"
              @click="openNodes(profile)"
            >
              {{ t("节点 {count}", { count: profile.nodeCount }) }}
            </button>
            <template v-if="profile.regionGroups">
              <button
                v-for="group in profile.groups"
                :key="group.name"
                type="button"
                class="rounded-full border border-line bg-surface px-2 py-0.5 text-[10.5px] leading-4 text-ink-2 transition-colors hover:border-brand-line hover:text-brand-text"
                :title="t('查看 {region} 节点', { region: group.name })"
                @click="openNodes(profile, group.name)"
              >
                {{ group.name }} · {{ group.count }}
              </button>
              <span v-if="profile.groups.length === 0" class="text-[11px] text-ink-3">{{ t("暂无节点") }}</span>
            </template>
            <span v-else class="text-[11px] text-ink-3">{{ t("未启用地区分组") }}</span>
          </div>

          <!-- Multi-format subscription link -->
          <div class="mt-2.5 min-w-0">
            <div class="flex flex-wrap items-center justify-between gap-2">
              <span class="text-[11px] text-ink-3">{{ t("订阅链接") }}</span>
              <UiSegmented
                :model-value="getProfileFormat(profile.id)"
                :options="formatOptions"
                @update:model-value="(val) => setProfileFormat(profile.id, val)"
              />
            </div>
            <div class="mt-1.5 flex items-start gap-2 rounded-field border border-line bg-surface px-2.5 py-2">
              <code class="mono min-w-0 flex-1 break-all text-[11.5px] leading-relaxed text-ink">{{ buildProfileLink(profile) }}</code>
              <UiButton
                variant="ghost"
                size="sm"
                class="st-copy-compact shrink-0"
                :class="{ 'is-copied': isCopied(copyKey(profile)) }"
                :title="isCopied(copyKey(profile)) ? t('已复制') : t('复制')"
                :aria-label="isCopied(copyKey(profile)) ? t('已复制') : t('复制')"
                @click="copyLink(profile)"
              >
                <Check v-if="isCopied(copyKey(profile))" class="h-3.5 w-3.5" />
                <Copy v-else class="h-3.5 w-3.5" />
                {{ isCopied(copyKey(profile)) ? t("已复制") : t("复制") }}
              </UiButton>
            </div>
            <p v-if="!normalizedBaseUrl" class="mt-1 text-[11px] text-ink-3">
              {{ t("未配置公开访问地址，请手动在路径前补全域名。") }}
            </p>
          </div>

          <p class="mt-2 text-[11px] text-ink-3">
            <template v-if="profile.lastAccessAt">
              {{ t("已拉取 {count} 次 · 最近 {time}", { count: profile.accessCount, time: formatFullTime(profile.lastAccessAt) }) }}
            </template>
            <template v-else>{{ t("尚未被客户端拉取") }}</template>
          </p>

          <div class="mt-auto flex flex-wrap items-center gap-1.5 pt-3">
            <UiButton variant="quiet" size="sm" @click="openNodes(profile)">
              <Server class="h-3 w-3" />
              {{ t("查看节点") }}
            </UiButton>
            <UiButton
              variant="quiet"
              size="sm"
              :disabled="refreshingProfileIds.has(profile.id) || profile.sourceIds.length === 0"
              @click="refreshProfileSources(profile)"
            >
              <RefreshCw class="h-3 w-3" :class="{ 'animate-spin': refreshingProfileIds.has(profile.id) }" />
              {{ refreshingProfileIds.has(profile.id) ? t("刷新中") : t("刷新源") }}
            </UiButton>
            <UiButton variant="ghost" size="sm" @click="openEdit(profile)">
              <Pencil class="h-3 w-3" />
              {{ t("编辑") }}
            </UiButton>
            <UiButton variant="ghost" size="sm" @click="pendingAction = { kind: 'reset', profile }">
              <RotateCcw class="h-3 w-3" />
              {{ t("重置链接") }}
            </UiButton>
            <UiButton
              variant="ghost"
              size="sm"
              class="ml-auto text-danger hover:text-danger"
              @click="pendingAction = { kind: 'delete', profile }"
            >
              <Trash2 class="h-3 w-3" />
              {{ t("删除") }}
            </UiButton>
          </div>
        </article>
      </div>
    </template>

    <AggNodesDialog
      :open="nodesDialog.open"
      mode="profile"
      :target-id="nodesDialog.profileId"
      :title="nodesDialog.title"
      :initial-region="nodesDialog.initialRegion"
      @update:open="(val) => (nodesDialog.open = val)"
      @notify="(msg, tone) => emit('notify', msg, tone)"
    />

    <UiDialog
      :open="formOpen"
      :title="editing ? t('编辑聚合分组') : t('新建聚合分组')"
      :description="t('配置订阅源、过滤与处理规则，下方实时预览输出节点')"
      size="lg"
      @update:open="(value) => !value && closeForm()"
    >
      <form id="agg-profile-form" class="space-y-4" @submit.prevent="submitForm">
        <el-alert v-if="formError" :title="formError" type="error" :closable="false" show-icon class="st-el-alert" />

        <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
          <div>
            <label class="st-label st-label--required">{{ t("分组名称") }}</label>
            <el-input v-model="form.name" maxlength="60" :placeholder="t('例如 主力日常')" />
          </div>
          <div>
            <label class="st-label">{{ t("说明（可选）") }}</label>
            <el-input v-model="form.description" maxlength="200" :placeholder="t('记录用途或包含的机场')" />
          </div>
        </div>

        <div>
          <div class="mb-1.5 flex flex-wrap items-center justify-between gap-2">
            <span class="st-label !mb-0">{{ t("订阅源") }}</span>
            <div class="flex items-center gap-1.5">
              <UiButton type="button" variant="ghost" size="sm" class="h-7 px-2 text-[11px]" @click="selectAllSources">{{ t("全选") }}</UiButton>
              <UiButton type="button" variant="ghost" size="sm" class="h-7 px-2 text-[11px]" @click="selectEnabledSources">{{ t("仅选启用") }}</UiButton>
              <UiButton type="button" variant="ghost" size="sm" class="h-7 px-2 text-[11px]" @click="clearSources">{{ t("清空") }}</UiButton>
            </div>
          </div>
          <p v-if="sources.length === 0" class="rounded-field border border-line bg-soft px-3 py-2 text-xs text-ink-3">
            {{ t("还没有订阅源，请先到「订阅源」页添加。") }}
          </p>
          <div v-else class="st-scroll-stable grid max-h-48 grid-cols-1 gap-2 overflow-y-auto pr-1 sm:grid-cols-2">
            <label
              v-for="source in sources"
              :key="source.id"
              class="flex cursor-pointer items-start gap-2 rounded-field border px-3 py-2 text-xs transition-colors"
              :class="form.sourceIds.includes(source.id) ? 'border-brand-line bg-brand-soft' : 'border-line bg-soft'"
            >
              <input
                v-model="form.sourceIds"
                type="checkbox"
                :value="source.id"
                class="mt-0.5 h-4 w-4 shrink-0 accent-[var(--st-brand)]"
              />
              <span class="min-w-0 flex-1">
                <span class="flex items-center gap-1.5 font-medium text-ink">
                  <span class="h-1.5 w-1.5 shrink-0 rounded-full" :class="sourceDotClass(source)" />
                  <span class="truncate">{{ source.name }}</span>
                </span>
                <span class="mt-0.5 block text-[11px] text-ink-3">
                  {{ t("{count} 节点 · {status}", { count: source.nodeCount, status: source.enabled ? source.format || t("待抓取") : t("已停用") }) }}
                </span>
              </span>
            </label>
          </div>
        </div>

        <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
          <div>
            <label class="st-label">{{ t("包含关键词（可选）") }}</label>
            <el-input
              v-model="form.includeKeywords"
              type="textarea"
              :rows="2"
              :placeholder="t('例如 香港|日本')"
              spellcheck="false"
            />
            <p class="st-hint">{{ t("支持 | 或换行分隔，留空保留全部。") }}</p>
          </div>
          <div>
            <label class="st-label">{{ t("排除关键词（可选）") }}</label>
            <el-input
              v-model="form.excludeKeywords"
              type="textarea"
              :rows="2"
              :placeholder="t('例如 官网|测试|过期')"
              spellcheck="false"
            />
            <p class="st-hint">{{ t("自动过滤流量/到期信息节点并重名编号。") }}</p>
          </div>
        </div>

        <div class="grid grid-cols-1 gap-2 sm:grid-cols-2">
          <div class="flex items-center justify-between gap-3 rounded-field border border-line bg-soft px-3 py-2.5">
            <div>
              <p class="text-xs font-medium text-ink">{{ t("自动地区分组") }}</p>
              <p class="st-hint !mb-0 !mt-0.5">{{ t("生成地区 Clash 策略组") }}</p>
            </div>
            <UiSwitch v-model="form.regionGroups" :label="t('自动地区分组')" />
          </div>
          <div class="flex items-center justify-between gap-3 rounded-field border border-line bg-soft px-3 py-2.5">
            <div>
              <p class="text-xs font-medium text-ink">{{ t("源名前缀") }}</p>
              <p class="st-hint !mb-0 !mt-0.5">{{ t("节点前追加 [订阅源名]") }}</p>
            </div>
            <UiSwitch v-model="form.prefixSourceName" :label="t('源名前缀')" />
          </div>
          <div class="flex items-center justify-between gap-3 rounded-field border border-line bg-soft px-3 py-2.5">
            <div>
              <p class="text-xs font-medium text-ink">{{ t("智能去重") }}</p>
              <p class="st-hint !mb-0 !mt-0.5">{{ t("按协议、地址与端口去重") }}</p>
            </div>
            <UiSwitch v-model="form.dedupNodes" :label="t('智能去重')" />
          </div>
          <div class="flex items-center justify-between gap-3 rounded-field border border-line bg-soft px-3 py-2.5">
            <div>
              <p class="text-xs font-medium text-ink">{{ t("启用分组") }}</p>
              <p class="st-hint !mb-0 !mt-0.5">{{ t("停用后链接返回 404") }}</p>
            </div>
            <UiSwitch v-model="form.enabled" :label="t('启用分组')" />
          </div>
        </div>

        <div class="max-w-[220px]">
          <label class="st-label">{{ t("节点排序") }}</label>
          <UiSelect
            :model-value="form.nodeSort"
            :options="sortOptions"
            :aria-label="t('节点排序')"
            @update:model-value="(val) => (form.nodeSort = val === 'region' || val === 'name' ? val : 'default')"
          />
        </div>

        <!-- Live preview panel -->
        <section class="rounded-card border border-line bg-soft p-3">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <div class="flex flex-wrap items-center gap-2 text-xs">
              <span class="font-semibold text-ink">{{ t("实时预览") }}</span>
              <span v-if="previewLoading" class="text-ink-3">{{ t("计算中...") }}</span>
              <template v-else-if="previewData">
                <el-tag class="st-pill st-pill--compact st-pill--ok mono">
                  {{ t("输出 {count} / {raw}", { count: previewData.total, raw: previewData.totalRaw }) }}
                </el-tag>
                <el-tag v-if="previewData.dedupedCount > 0" class="st-pill st-pill--compact st-pill--accent mono">
                  {{ t("去重 {count}", { count: previewData.dedupedCount }) }}
                </el-tag>
              </template>
              <span v-else class="text-ink-3">{{ t("选择订阅源后显示预览") }}</span>
            </div>
            <UiButton
              v-if="previewData && previewData.nodes.length > 0"
              type="button"
              variant="ghost"
              size="sm"
              class="h-7 px-2 text-[11px]"
              @click="previewNodesOpen = !previewNodesOpen"
            >
              <ChevronDown
                class="h-3.5 w-3.5 transition-transform duration-200"
                :class="{ 'rotate-180': previewNodesOpen }"
              />
              {{ previewNodesOpen ? t("收起节点") : t("预览节点") }}
            </UiButton>
          </div>

          <div v-if="previewData && previewData.regions.length > 0" class="mt-2 flex flex-wrap gap-1.5">
            <span
              v-for="region in previewData.regions"
              :key="region.name"
              class="rounded-full border border-line bg-surface px-2 py-0.5 text-[10.5px] text-ink-2"
            >
              {{ region.name }} · {{ region.count }}
            </span>
          </div>

          <div v-if="previewData && previewData.protocols.length > 0" class="mt-2 flex flex-wrap gap-1.5">
            <span
              v-for="proto in previewData.protocols"
              :key="proto.name"
              class="mono rounded border border-line bg-surface px-1.5 py-0.5 text-[10.5px] uppercase text-ink-3"
            >
              {{ proto.name }} {{ proto.count }}
            </span>
          </div>

          <UiCollapse :open="previewNodesOpen && Boolean(previewData && previewData.nodes.length > 0)">
            <div v-if="previewData" class="mt-2.5 max-h-52 overflow-y-auto rounded-field border border-line bg-surface">
              <div
                v-for="node in previewData.nodes.slice(0, 30)"
                :key="node.index"
                class="flex items-center justify-between gap-2 border-b border-line px-2.5 py-1.5 text-[11.5px] last:border-b-0"
              >
                <span class="min-w-0 flex-1 truncate text-ink">{{ node.name }}</span>
                <span class="mono shrink-0 text-[10.5px] uppercase text-ink-3">{{ node.protocol }}</span>
              </div>
              <p v-if="previewData.nodes.length > 30" class="px-2.5 py-1.5 text-center text-[11px] text-ink-3">
                {{ t("仅展示前 30 条，保存后可通过「查看节点」浏览全部") }}
              </p>
            </div>
          </UiCollapse>
        </section>
      </form>
      <template #footer>
        <UiButton variant="quiet" size="sm" :disabled="saving" @click="closeForm">{{ t("取消") }}</UiButton>
        <UiButton type="submit" form="agg-profile-form" variant="primary" size="sm" :loading="saving">
          {{ saving ? t("保存中...") : editing ? t("保存修改") : t("创建分组") }}
        </UiButton>
      </template>
    </UiDialog>

    <ConfirmDialog
      :open="pendingAction !== null"
      :title="pendingTitle"
      :message="pendingMessage"
      :confirm-label="pendingConfirmLabel"
      :loading="confirming"
      @update:open="(value) => !value && (pendingAction = null)"
      @confirm="runPendingAction"
    />
  </div>
</template>
