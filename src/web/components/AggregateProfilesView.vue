<script setup lang="ts">
import { t } from "@shared/i18n";
import type {
  AggNodeSort,
  AggProfileInput,
  AggProfilePreviewResponse,
  AggProfileView,
  AggSourceView,
  RemoteConfigItem,
  RemoteConfigTag,
} from "@shared/types";
import {
  BarChart3,
  Check,
  ChevronRight,
  CircleAlert,
  Copy,
  Layers,
  Pencil,
  Plus,
  RefreshCw,
  Search,
  Server,
  Share2,
  Trash2,
} from "lucide-vue-next";
import { computed, onBeforeUnmount, onMounted, reactive, ref, watch } from "vue";
import { tagStyle } from "@shared/remoteConfig";
import { api } from "../api";
import { copyToClipboard } from "../clipboard";
import { formatBytes, formatFullTime } from "../format";
import { useCopyFeedback } from "../composables/useCopyFeedback";
import AggExportDialog from "./AggExportDialog.vue";
import AggNodesDialog from "./AggNodesDialog.vue";
import AggProfileStatsDialog from "./AggProfileStatsDialog.vue";
import ConfirmDialog from "./ui/ConfirmDialog.vue";
import EmptyState from "./ui/EmptyState.vue";
import UiButton from "./ui/UiButton.vue";
import UiDialog from "./ui/UiDialog.vue";
import UiPageLoading from "./ui/UiPageLoading.vue";
import UiSegmented from "./ui/UiSegmented.vue";
import UiSelect from "./ui/UiSelect.vue";
import UiSwitch from "./ui/UiSwitch.vue";

const emit = defineEmits<{
  notify: [msg: string, tone?: "ok" | "err" | "warn"];
  openPublicSettings: [section?: "services" | "shortlink" | "base-url"];
  openSources: [];
}>();

const { isCopied, markCopied } = useCopyFeedback();

const profiles = ref<AggProfileView[]>([]);
const sources = ref<AggSourceView[]>([]);
const publicAggregationEnabled = ref(true);
const publicConvertEnabled = ref(true);
const publicBaseUrl = ref("");
const remoteConfigs = ref<RemoteConfigItem[]>([]);
const loading = ref(true);
const ready = ref(false);

const refreshingProfileIds = reactive(new Set<number>());
const togglingProfileIds = reactive(new Set<number>());

const search = ref("");
const statusFilter = ref("all");

const CUSTOM_RULE_VALUE = "__custom__";

const formOpen = ref(false);
const editing = ref<AggProfileView | null>(null);
const formRuleMode = ref("");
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
  ruleConfigUrl: "",
  enabled: true,
});
const formError = ref("");
const saving = ref(false);

// Live preview inside create/edit dialog
const previewLoading = ref(false);
const previewData = ref<AggProfilePreviewResponse | null>(null);
let previewTimer: ReturnType<typeof setTimeout> | null = null;
let previewSeq = 0;

const nodesDialog = reactive({
  open: false,
  profileId: null as number | null,
  title: "",
});

const exportDialog = reactive({
  open: false,
  profile: null as AggProfileView | null,
});

const statsDialog = reactive({
  open: false,
  profile: null as AggProfileView | null,
});

const pendingDelete = ref<AggProfileView | null>(null);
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

const sortOptions = computed(() => [
  { value: "default", label: t("按源顺序") },
  { value: "region", label: t("按地区排序") },
  { value: "name", label: t("按名称排序") },
]);

const ruleConfigGroups = computed(() => {
  const groups: { label: string; options: { label: string; value: string; tags?: RemoteConfigTag[] }[] }[] = [];
  const index = new Map<string, number>();
  for (const item of remoteConfigs.value) {
    const groupLabel = item.group.trim() || t("未分组");
    let at = index.get(groupLabel);
    if (at === undefined) {
      at = groups.length;
      index.set(groupLabel, at);
      groups.push({ label: groupLabel, options: [] });
    }
    groups[at]!.options.push({ label: item.label, value: item.url, tags: item.tags });
  }
  return groups;
});

const ruleTagMap = computed(() => {
  const map = new Map<string, RemoteConfigTag[]>();
  for (const item of remoteConfigs.value) {
    if (item.tags?.length) map.set(item.url, item.tags);
  }
  return map;
});

const customRuleValue = computed(() => {
  const value = form.ruleConfigUrl.trim();
  if (!value) return "";
  return remoteConfigs.value.some((item) => item.url === value) ? "" : value;
});

function ruleTagsForUrl(url: string): RemoteConfigTag[] {
  return ruleTagMap.value.get(url.trim()) ?? [];
}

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
const baseHostLabel = computed(() => {
  if (!normalizedBaseUrl.value) return "";
  try {
    return new URL(normalizedBaseUrl.value).host;
  } catch {
    return normalizedBaseUrl.value;
  }
});

const pendingDeleteMessage = computed(() =>
  pendingDelete.value
    ? t("确认删除聚合分组「{name}」吗？订阅源不会被删除。", {
        name: pendingDelete.value.name,
      })
    : "",
);

async function load(silent = false) {
  if (!silent && !ready.value) loading.value = true;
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
      publicConvertEnabled.value = settings.publicConvertEnabled !== false;
      publicBaseUrl.value = (settings.publicBaseUrl || settings.shortLinkPublicBaseUrl || "").trim();
      remoteConfigs.value = Array.isArray(settings.remoteConfigs) ? settings.remoteConfigs : [];
    }
    if (exportDialog.open && exportDialog.profile) {
      const fresh = profileRes.items.find((item) => item.id === exportDialog.profile!.id);
      if (fresh) exportDialog.profile = fresh;
    }
    if (statsDialog.open && statsDialog.profile) {
      const fresh = profileRes.items.find((item) => item.id === statsDialog.profile!.id);
      if (fresh) statsDialog.profile = fresh;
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

function ruleDisplayLabel(url: string): string {
  const trimmed = url.trim();
  if (!trimmed) return "";
  const matched = remoteConfigs.value.find((item) => item.url === trimmed);
  return matched ? matched.label : t("自定义规则");
}

function profileTraffic(profile: AggProfileView): {
  used: number;
  total: number;
  remaining: number;
  percent: number;
} | null {
  let total = 0;
  let used = 0;
  for (const source of linkedSources(profile)) {
    if (source.total != null && source.total > 0) {
      total += source.total;
      used += (source.upload ?? 0) + (source.download ?? 0);
    }
  }
  if (total <= 0) return null;
  const remaining = Math.max(0, total - used);
  return { used, total, remaining, percent: Math.min(100, Math.round((used / total) * 100)) };
}

function profileExpirePill(
  profile: AggProfileView,
): { label: string; className: string; title: string } | null {
  let earliest: number | null = null;
  for (const source of linkedSources(profile)) {
    if (source.expireAt != null && source.expireAt > 0) {
      earliest = earliest == null ? source.expireAt : Math.min(earliest, source.expireAt);
    }
  }
  if (earliest == null) return null;
  const ms = earliest * 1000;
  const diff = ms - Date.now();
  const title = formatFullTime(ms);
  if (diff <= 0) return { label: t("已过期"), className: "st-pill--danger", title };
  const days = Math.ceil(diff / 86_400_000);
  if (days <= 1) return { label: t("不足 1 天"), className: "st-pill--warn", title };
  if (days <= 7) {
    return { label: t("{count} 天后到期", { count: days }), className: "st-pill--warn", title };
  }
  return { label: t("剩余 {count} 天", { count: days }), className: "st-pill--ok", title };
}

function trafficTone(percent: number): string {
  if (percent >= 90) return "is-danger";
  if (percent >= 75) return "is-warn";
  return "";
}

function quickProfileUrl(profile: AggProfileView): string {
  return normalizedBaseUrl.value ? `${normalizedBaseUrl.value}${profile.link}` : profile.link;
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

function openExport(profile: AggProfileView) {
  exportDialog.profile = profile;
  exportDialog.open = true;
}

function openStats(profile: AggProfileView) {
  statsDialog.profile = profile;
  statsDialog.open = true;
}

function openNodes(profile: AggProfileView) {
  nodesDialog.profileId = profile.id;
  nodesDialog.title = t("输出节点 · {name}", { name: profile.name });
  nodesDialog.open = true;
}

function goAddSources() {
  closeForm();
  emit("openSources");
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

function syncFormRuleMode(url: string) {
  const trimmed = url.trim();
  if (!trimmed) {
    formRuleMode.value = "";
    return;
  }
  formRuleMode.value = remoteConfigs.value.some((item) => item.url === trimmed)
    ? trimmed
    : CUSTOM_RULE_VALUE;
}

function onFormRuleModeChange(mode: string) {
  formRuleMode.value = mode;
  if (mode === "") {
    form.ruleConfigUrl = "";
  } else if (mode !== CUSTOM_RULE_VALUE) {
    form.ruleConfigUrl = mode;
  }
}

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
    ruleConfigUrl: "",
    enabled: true,
  });
  syncFormRuleMode("");
  formError.value = "";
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
    ruleConfigUrl: profile.ruleConfigUrl || "",
    enabled: profile.enabled,
  });
  syncFormRuleMode(profile.ruleConfigUrl || "");
  formError.value = "";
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
    ruleConfigUrl: formRuleMode.value === "" ? "" : form.ruleConfigUrl.trim(),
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

async function copyQuickLink(profile: AggProfileView) {
  const link = quickProfileUrl(profile);
  try {
    await copyToClipboard(link);
    markCopied(`agg-quick:${profile.id}`);
    emit("notify", t("已复制订阅链接"), "ok");
  } catch {
    emit("notify", t("复制失败，请手动复制"), "err");
  }
}

async function confirmDelete() {
  const target = pendingDelete.value;
  if (!target || confirming.value) return;
  confirming.value = true;
  try {
    await api.deleteAggProfile(target.id);
    profiles.value = profiles.value.filter((item) => item.id !== target.id);
    pendingDelete.value = null;
    emit("notify", t("已删除聚合分组「{name}」", { name: target.name }), "ok");
  } catch (err) {
    emit(
      "notify",
      t("删除分组失败：{reason}", {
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
      <!-- Integrated top bar -->
      <div class="st-conv-top">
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
              <p class="st-stat-label">{{ t("关联源") }}</p>
              <p class="st-stat-value">{{ summary.sources }}</p>
              <p class="st-stat-meta">{{ t("已去重统计") }}</p>
            </div>
            <div class="st-stat-cell">
              <p class="st-stat-label">{{ t("累计拉取") }}</p>
              <p class="st-stat-value">{{ summary.access }}</p>
              <p class="st-stat-meta">{{ t("全部聚合分组总计") }}</p>
            </div>
          </div>
        </section>
        <div v-if="profiles.length > 0" class="st-conv-top-actions">
          <UiButton variant="primary" size="sm" @click="openCreate">
            <Plus class="h-3.5 w-3.5" />
            {{ t("新建分组") }}
          </UiButton>
        </div>
      </div>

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

      <section v-if="!normalizedBaseUrl" class="st-service-banner" role="status">
        <div class="st-service-banner-main">
          <span class="st-head-icon st-head-icon--amber"><CircleAlert class="h-3.5 w-3.5" /></span>
          <div class="min-w-0">
            <h3 class="st-service-banner-title">{{ t("尚未配置公开访问地址") }}</h3>
            <p class="st-service-banner-desc">
              {{ t("请先设置本站公网域名，配置完成后即可复制完整订阅链接、扫码订阅或一键导入客户端。") }}
            </p>
          </div>
        </div>
        <UiButton variant="primary" size="sm" @click="emit('openPublicSettings', 'base-url')">
          {{ t("前往配置") }}
        </UiButton>
      </section>

      <!-- Compact filter + public base URL status pill -->
      <section v-if="profiles.length > 0" class="st-agg-toolbar">
        <div class="min-w-[180px] flex-1">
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
        <button
          v-if="normalizedBaseUrl"
          type="button"
          class="st-agg-base-pill is-ready"
          @click="emit('openPublicSettings', 'base-url')"
        >
          <span class="h-1.5 w-1.5 shrink-0 rounded-full bg-ok" />
          <span class="mono truncate">{{ baseHostLabel }}</span>
        </button>
      </section>

      <UiPageLoading v-if="loading && profiles.length === 0" :label="t('正在读取聚合分组...')" />
      <div v-else-if="profiles.length === 0" class="st-card">
        <EmptyState
          v-if="sources.length === 0"
          :icon="Layers"
          :title="t('请先添加订阅源')"
          :description="t('聚合分组需要将一个或多个订阅源组合输出，请先前往「订阅源」添加至少一条上游订阅。')"
        >
          <template #action>
            <UiButton variant="primary" size="sm" @click="emit('openSources')">
              {{ t("前往添加订阅源") }}
            </UiButton>
          </template>
        </EmptyState>
        <EmptyState
          v-else
          :icon="Layers"
          :title="t('还没有聚合分组')"
          :description="t('新建分组并选择订阅源，即可生成自动识别客户端的私有订阅链接。')"
        >
          <template #action>
            <UiButton variant="primary" size="sm" @click="openCreate">
              <Plus class="h-3.5 w-3.5" />
              {{ t("新建分组") }}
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

      <!-- MiSub-inspired profile cards -->
      <div v-else class="st-auto-grid">
        <article
          v-for="profile in filteredProfiles"
          :key="profile.id"
          class="st-card st-agg-card"
          :class="profile.enabled ? 'is-enabled' : 'is-disabled'"
        >
          <div class="st-agg-card__body">
            <!-- Header -->
            <div class="flex items-start justify-between gap-3">
              <div class="flex min-w-0 items-center gap-2.5">
                <span class="st-agg-icon" :class="profile.enabled ? 'is-violet' : 'is-disabled'">
                  <Layers class="h-4 w-4" />
                </span>
                <div class="min-w-0">
                  <h3 class="truncate font-display text-[0.98rem] font-semibold text-ink">{{ profile.name }}</h3>
                  <p class="text-[11.5px] text-ink-3">
                    {{
                      t("{sources} 个订阅源 · 拉取 {count} 次", {
                        sources: profile.sourceIds.length,
                        count: profile.accessCount,
                      })
                    }}
                  </p>
                </div>
              </div>
              <div class="flex flex-col items-end gap-1">
                <UiSwitch
                  :model-value="profile.enabled"
                  :disabled="togglingProfileIds.has(profile.id)"
                  :label="profile.enabled ? t('停用分组') : t('启用分组')"
                  @update:model-value="(val) => toggleEnabled(profile, Boolean(val))"
                />
                <span
                  class="text-[10.5px] font-medium leading-none"
                  :class="profile.enabled ? 'text-ok' : 'text-ink-3'"
                >
                  {{ profile.enabled ? t("已启用") : t("已停用") }}
                </span>
              </div>
            </div>

            <p v-if="profile.description" class="mt-2 truncate text-[11.5px] text-ink-2" :title="profile.description">
              {{ profile.description }}
            </p>
            <div v-if="profileTraffic(profile)" class="st-agg-traffic mt-2.5">
              <div class="flex items-center justify-between gap-2 text-[11px] text-ink-2">
                <span class="mono">
                  {{ formatBytes(profileTraffic(profile)?.used ?? 0) }} /
                  {{ formatBytes(profileTraffic(profile)?.total ?? 0) }}
                </span>
                <span>{{ t("剩余 {size}", { size: formatBytes(profileTraffic(profile)?.remaining ?? 0) }) }}</span>
              </div>
              <div class="st-agg-traffic-bar">
                <span
                  :style="{ width: `${profileTraffic(profile)?.percent ?? 0}%` }"
                  :class="trafficTone(profileTraffic(profile)?.percent ?? 0)"
                />
              </div>
              <div class="mt-1.5 flex flex-wrap items-center gap-1.5">
                <el-tag
                  v-if="profileExpirePill(profile)"
                  class="st-pill st-pill--compact"
                  :class="profileExpirePill(profile)?.className"
                  :title="profileExpirePill(profile)?.title"
                >
                  {{ profileExpirePill(profile)?.label }}
                </el-tag>
                <span class="text-[10.5px] text-ink-3">{{ t("按关联源合计") }}</span>
              </div>
            </div>

            <!-- Hero metric row -->
            <div class="mt-3.5 flex flex-wrap items-center justify-between gap-2">
              <button
                type="button"
                class="st-agg-node-btn"
                :title="t('点击查看节点')"
                @click="openNodes(profile)"
              >
                <Server class="h-3.5 w-3.5 shrink-0 text-brand-text" />
                <span class="mono text-[1.15rem] font-bold leading-none text-ink">{{ profile.nodeCount }}</span>
                <span class="text-[11.5px] font-medium text-ink-2">{{ t("节点") }}</span>
                <ChevronRight class="h-3.5 w-3.5 text-ink-3" />
              </button>
              <div class="flex flex-wrap items-center gap-1">
                <el-tag v-if="profile.prefixSourceName" class="st-pill st-pill--compact">{{ t("前缀") }}</el-tag>
                <el-tag v-if="profile.dedupNodes" class="st-pill st-pill--compact st-pill--accent">{{ t("去重") }}</el-tag>
                <el-tag v-if="nodeSortLabel(profile.nodeSort)" class="st-pill st-pill--compact">{{ nodeSortLabel(profile.nodeSort) }}</el-tag>
                <template v-if="profile.ruleConfigUrl">
                  <el-tag class="st-pill st-pill--compact st-pill--accent" :title="profile.ruleConfigUrl">
                    {{ ruleDisplayLabel(profile.ruleConfigUrl) }}
                  </el-tag>
                  <span
                    v-for="tag in ruleTagsForUrl(profile.ruleConfigUrl)"
                    :key="tag.text"
                    class="st-rule-tag"
                    :style="tagStyle(tag.color)"
                  >
                    {{ tag.text }}
                  </span>
                </template>
              </div>
            </div>

            <!-- Compact source composition -->
            <div class="mt-2.5 flex flex-wrap items-center gap-1.5">
              <span
                v-for="source in linkedSources(profile).slice(0, 4)"
                :key="source.id"
                class="inline-flex items-center gap-1.5 rounded-full border border-line bg-soft px-2 py-0.5 text-[11px] text-ink-2"
              >
                <span class="h-1.5 w-1.5 rounded-full" :class="sourceDotClass(source)" />
                <span class="max-w-[120px] truncate">{{ source.name }}</span>
              </span>
              <span
                v-if="linkedSources(profile).length > 4"
                class="rounded-full border border-line bg-soft px-2 py-0.5 text-[11px] text-ink-3"
              >
                +{{ linkedSources(profile).length - 4 }}
              </span>
              <el-tag v-if="sourceMissingCount(profile) > 0" class="st-pill st-pill--warn st-pill--compact">
                {{ t("缺失 {count}", { count: sourceMissingCount(profile) }) }}
              </el-tag>
              <span v-if="profile.sourceIds.length === 0" class="text-[11px] text-warn">{{ t("未选订阅源") }}</span>
            </div>

            <!-- Minimal quick-copy bar (only when enabled and public base URL is configured) -->
            <div v-if="normalizedBaseUrl && profile.enabled" class="st-agg-link-bar mt-3">
              <span class="st-agg-auto-badge">
                {{ profile.ruleConfigUrl && publicConvertEnabled ? t("规则转换") : t("自动识别") }}
              </span>
              <code class="mono min-w-0 flex-1 truncate text-[11.5px] text-ink-2" :title="quickProfileUrl(profile)">
                {{ quickProfileUrl(profile) }}
              </code>
              <button
                type="button"
                class="st-agg-copy-btn"
                :class="{ 'is-copied': isCopied(`agg-quick:${profile.id}`) }"
                :title="isCopied(`agg-quick:${profile.id}`) ? t('已复制') : t('复制')"
                :aria-label="isCopied(`agg-quick:${profile.id}`) ? t('已复制') : t('复制')"
                @click="copyQuickLink(profile)"
              >
                <Check v-if="isCopied(`agg-quick:${profile.id}`)" class="h-3.5 w-3.5" />
                <Copy v-else class="h-3.5 w-3.5" />
              </button>
            </div>
            <p v-else-if="normalizedBaseUrl && !profile.enabled" class="mt-3 text-[11.5px] text-ink-3">
              {{ t("分组已停用，启用后恢复订阅访问") }}
            </p>
          </div>

          <!-- Separated subtle footer -->
          <footer class="st-agg-card__foot">
            <UiButton variant="primary" size="sm" @click="openExport(profile)">
              <Share2 class="h-3.5 w-3.5" />
              {{ t("导出订阅") }}
            </UiButton>
            <div class="flex items-center gap-0.5">
              <el-button
                text
                class="st-el-icon-btn"
                :title="t('统计与日志')"
                :aria-label="t('统计与日志')"
                @click="openStats(profile)"
              >
                <BarChart3 class="h-3.5 w-3.5" />
              </el-button>
              <el-button
                text
                class="st-el-icon-btn"
                :disabled="refreshingProfileIds.has(profile.id) || profile.sourceIds.length === 0"
                :title="t('刷新关联源')"
                :aria-label="t('刷新关联源')"
                @click="refreshProfileSources(profile)"
              >
                <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': refreshingProfileIds.has(profile.id) }" />
              </el-button>
              <el-button
                text
                class="st-el-icon-btn"
                :title="t('编辑')"
                :aria-label="t('编辑')"
                @click="openEdit(profile)"
              >
                <Pencil class="h-3.5 w-3.5" />
              </el-button>
              <el-button
                text
                class="st-el-icon-btn text-danger hover:text-danger"
                :title="t('删除')"
                :aria-label="t('删除')"
                @click="pendingDelete = profile"
              >
                <Trash2 class="h-3.5 w-3.5" />
              </el-button>
            </div>
          </footer>
        </article>
      </div>
    </template>

    <AggExportDialog
      :open="exportDialog.open"
      :profile="exportDialog.profile"
      :public-base-url="publicBaseUrl"
      :public-convert-enabled="publicConvertEnabled"
      :remote-configs="remoteConfigs"
      @update:open="(val) => (exportDialog.open = val)"
      @notify="(msg, tone) => emit('notify', msg, tone)"
      @open-public-settings="(section) => emit('openPublicSettings', section)"
    />

    <AggProfileStatsDialog
      :open="statsDialog.open"
      :profile="statsDialog.profile"
      :public-base-url="publicBaseUrl"
      @update:open="(val) => (statsDialog.open = val)"
      @notify="(msg, tone) => emit('notify', msg, tone)"
      @changed="load(true)"
      @open-public-settings="(section) => emit('openPublicSettings', section)"
    />

    <AggNodesDialog
      :open="nodesDialog.open"
      mode="profile"
      :target-id="nodesDialog.profileId"
      :title="nodesDialog.title"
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
          <div
            v-if="sources.length === 0"
            class="flex flex-wrap items-center justify-between gap-2 rounded-field border border-line bg-soft px-3 py-2.5 text-xs text-ink-2"
          >
            <span>{{ t("还没有订阅源，请先到「订阅源」页添加。") }}</span>
            <UiButton type="button" variant="quiet" size="sm" @click="goAddSources">
              {{ t("前往添加订阅源") }}
            </UiButton>
          </div>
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
        </div>

        <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
          <div>
            <label class="st-label">{{ t("节点排序") }}</label>
            <UiSelect
              :model-value="form.nodeSort"
              :options="sortOptions"
              :aria-label="t('节点排序')"
              @update:model-value="(val) => (form.nodeSort = val === 'region' || val === 'name' ? val : 'default')"
            />
          </div>
          <div>
            <label class="st-label">{{ t("默认分流规则（可选）") }}</label>
            <el-select
              :model-value="formRuleMode"
              class="st-rule-select"
              popper-class="st-rule-popper"
              fit-input-width
              filterable
              :placeholder="t('不使用规则（直接输出聚合节点）')"
              :aria-label="t('默认分流规则')"
              @update:model-value="onFormRuleModeChange"
            >
              <template #label="{ label, value }">
                <span class="st-rule-selected">
                  <span class="st-rule-selected__label">{{ label }}</span>
                  <span v-if="ruleTagsForUrl(value).length" class="st-rule-tags">
                    <span
                      v-for="tag in ruleTagsForUrl(value)"
                      :key="tag.text"
                      class="st-rule-tag"
                      :style="tagStyle(tag.color)"
                    >
                      {{ tag.text }}
                    </span>
                  </span>
                </span>
              </template>
              <el-option :label="t('不使用规则（直接输出聚合节点）')" value="" />
              <el-option v-if="customRuleValue" :label="customRuleValue" :value="customRuleValue">
                <span class="st-rule-option">
                  <span class="st-rule-option__label mono">{{ customRuleValue }}</span>
                  <span class="st-rule-tag st-rule-tag--plain">{{ t("自定义规则") }}</span>
                </span>
              </el-option>
              <el-option-group
                v-for="group in ruleConfigGroups"
                :key="group.label"
                :label="group.label"
              >
                <el-option
                  v-for="item in group.options"
                  :key="item.value"
                  :label="item.label"
                  :value="item.value"
                >
                  <span class="st-rule-option">
                    <span class="st-rule-option__label">{{ item.label }}</span>
                    <span v-if="item.tags?.length" class="st-rule-tags">
                      <span
                        v-for="tag in item.tags"
                        :key="tag.text"
                        class="st-rule-tag"
                        :style="tagStyle(tag.color)"
                      >
                        {{ tag.text }}
                      </span>
                    </span>
                  </span>
                </el-option>
              </el-option-group>
              <el-option :label="t('自定义规则链接')" :value="CUSTOM_RULE_VALUE" />
            </el-select>
            <p class="st-hint">
              {{ t("与转换页共用同一份规则配置；留空时直接输出聚合节点，选择后拉取该分组链接会套用对应分流与策略组。") }}
            </p>
          </div>
        </div>
        <div v-if="formRuleMode === CUSTOM_RULE_VALUE">
          <label class="st-label">{{ t("自定义规则链接") }}</label>
          <el-input
            v-model="form.ruleConfigUrl"
            class="mono"
            :placeholder="t('输入自定义规则链接，如 https://example.com/rules.ini')"
            spellcheck="false"
          />
          <p class="st-hint">{{ t("支持 http(s):// 规则链接或本站 /__sg/rules/ 路径；导出时仍可临时更换。") }}</p>
        </div>

        <!-- Live preview panel -->
        <section class="rounded-card border border-line bg-soft p-3">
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
      :open="pendingDelete !== null"
      :title="t('删除聚合分组')"
      :message="pendingDeleteMessage"
      :confirm-label="t('删除分组')"
      :loading="confirming"
      @update:open="(value) => !value && (pendingDelete = null)"
      @confirm="confirmDelete"
    />
  </div>
</template>

<style scoped>
.st-rule-select {
  width: 100%;
}

.st-rule-select :deep(.el-select__selected-item) {
  min-width: 0;
}

.st-rule-option {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 4px 8px;
  min-width: 0;
}

.st-rule-option__label {
  min-width: 0;
  line-height: 1.5;
  overflow-wrap: anywhere;
}

.st-rule-tags {
  display: inline-flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 4px;
  flex: 0 0 auto;
}

.st-rule-tag {
  display: inline-flex;
  align-items: center;
  height: 18px;
  padding: 0 6px;
  border-radius: 999px;
  font-size: 10.5px;
  font-weight: 700;
  line-height: 1;
  letter-spacing: 0.01em;
  white-space: nowrap;
}

.st-rule-tag--plain {
  border: 1px solid var(--st-line);
  background: var(--st-bg-soft);
  color: var(--st-ink-2);
}

.st-rule-selected {
  display: flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
  width: 100%;
}

.st-rule-selected__label {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.st-rule-selected .st-rule-tag {
  height: 16px;
  padding: 0 5px;
  font-size: 9.5px;
}

.st-agg-traffic {
  display: grid;
  gap: 4px;
}

.st-agg-traffic-bar {
  position: relative;
  height: 4px;
  overflow: hidden;
  border-radius: 999px;
  background: var(--st-bg-soft);
}

.st-agg-traffic-bar > span {
  display: block;
  height: 100%;
  border-radius: inherit;
  background: var(--st-brand);
  transition: width 0.3s var(--st-ease);
}

.st-agg-traffic-bar > span.is-warn {
  background: var(--st-warn);
}

.st-agg-traffic-bar > span.is-danger {
  background: var(--st-danger);
}
.st-agg-toolbar {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
}
.st-agg-base-pill {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  max-width: 240px;
  height: 34px;
  padding: 0 11px;
  border: 1px solid var(--st-line);
  border-radius: 8px;
  background: var(--st-bg);
  color: var(--st-ink-2);
  font-size: 12px;
  cursor: pointer;
  transition: border-color var(--st-t-fast) var(--st-ease);
}
.st-agg-base-pill.is-warn {
  border-color: color-mix(in srgb, var(--st-warn) 35%, var(--st-line));
  background: color-mix(in srgb, var(--st-warn) 8%, var(--st-bg));
  color: var(--st-warn);
}
@media (hover: hover) and (pointer: fine) {
  .st-agg-base-pill:hover {
    border-color: var(--st-brand-line);
  }
}
.st-agg-card {
  position: relative;
  display: flex;
  flex-direction: column;
  overflow: hidden;
  border-top: 2px solid var(--st-line-2);
}
.st-agg-card.is-enabled {
  border-top-color: var(--st-violet);
}
.st-agg-card.is-disabled {
  opacity: 0.72;
}
.st-agg-card__body {
  display: flex;
  flex: 1 1 auto;
  flex-direction: column;
  padding: 16px 16px 12px;
  min-width: 0;
}
.st-agg-card__foot {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 6px;
  padding: 9px 10px 9px 14px;
  border-top: 1px solid var(--st-line);
  background: color-mix(in srgb, var(--st-bg-soft) 68%, var(--st-bg));
}
.st-agg-icon {
  display: inline-flex;
  flex: none;
  align-items: center;
  justify-content: center;
  width: 34px;
  height: 34px;
  border: 1px solid var(--st-line);
  border-radius: 10px;
}
.st-agg-icon.is-violet {
  background: var(--st-violet-soft);
  color: var(--st-violet);
}
.st-agg-icon.is-disabled {
  background: var(--st-bg-soft);
  color: var(--st-ink-3);
}
.st-agg-node-btn {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  min-height: 32px;
  padding: 4px 9px 4px 10px;
  border: 1px solid var(--st-line);
  border-radius: 9px;
  background: var(--st-bg-soft);
  cursor: pointer;
  transition:
    border-color var(--st-t-fast) var(--st-ease),
    background-color var(--st-t-fast) var(--st-ease);
}
@media (hover: hover) and (pointer: fine) {
  .st-agg-node-btn:hover {
    border-color: var(--st-brand-line);
    background: var(--st-brand-soft);
  }
}
@media (max-width: 639px) {
  .st-agg-node-btn {
    min-height: 36px;
  }
}
.st-agg-link-bar {
  display: flex;
  align-items: center;
  gap: 7px;
  padding: 6px 6px 6px 9px;
  border: 1px solid var(--st-line);
  border-radius: 9px;
  background: var(--st-bg-soft);
}
.st-agg-auto-badge {
  flex: none;
  padding: 1px 6px;
  border-radius: 999px;
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
  font-size: 10.5px;
  font-weight: 600;
  line-height: 1.5;
}
.st-agg-copy-btn {
  display: inline-flex;
  flex: none;
  align-items: center;
  justify-content: center;
  width: 28px;
  height: 28px;
  border: 1px solid var(--st-line);
  border-radius: 6px;
  background: var(--st-bg);
  color: var(--st-ink-2);
  cursor: pointer;
  transition:
    border-color var(--st-t-fast) var(--st-ease),
    color var(--st-t-fast) var(--st-ease),
    background-color var(--st-t-fast) var(--st-ease);
}
@media (hover: hover) and (pointer: fine) {
  .st-agg-copy-btn:hover {
    border-color: var(--st-brand-line);
    color: var(--st-brand-text);
  }
}
.st-agg-copy-btn.is-copied {
  border-color: color-mix(in srgb, var(--st-ok) 35%, var(--st-line));
  background: var(--st-ok-soft);
  color: var(--st-ok);
}
@media (max-width: 639px) {
  .st-agg-copy-btn {
    width: 34px;
    height: 34px;
  }
}
</style>
