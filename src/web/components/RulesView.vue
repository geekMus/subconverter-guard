<script setup lang="ts">
import { t } from "@shared/i18n";
import type {
  RuleProfileContent,
  RuleProfileStatus,
  RuleProfileSummary,
} from "@shared/types";
import {
  Check,
  CheckCircle2,
  CircleAlert,
  Copy,
  ListChecks,
  Pencil,
  Plus,
  RefreshCw,
  Search,
  Trash2,
  Upload,
} from "lucide-vue-next";
import { computed, onMounted, reactive, ref } from "vue";
import { api } from "../api";
import { copyToClipboard } from "../clipboard";
import { useCopyFeedback } from "../composables/useCopyFeedback";
import { formatFullTime, formatTime } from "../format";
import ConfirmDialog from "./ui/ConfirmDialog.vue";
import DataTable from "./ui/DataTable.vue";
import EmptyState from "./ui/EmptyState.vue";
import MobileCard from "./ui/MobileCard.vue";
import UiButton from "./ui/UiButton.vue";
import UiDialog from "./ui/UiDialog.vue";
import UiPageLoading from "./ui/UiPageLoading.vue";
import UiSelect from "./ui/UiSelect.vue";
import type { DataTableColumn } from "./ui/dataTable";
import RuleEditorView from "./RuleEditorView.vue";

const emit = defineEmits<{
  notify: [msg: string, tone?: "ok" | "err"];
  dirtyChange: [dirty: boolean, count: number];
  openPublicSettings: [section?: "services" | "shortlink"];
}>();

const { isCopied, markCopied } = useCopyFeedback();

const profiles = ref<RuleProfileSummary[]>([]);
const publicRulesEnabled = ref(true);
const publicBase = ref("");
const defaultContent = ref<RuleProfileContent | null>(null);
const loading = ref(true);
const ready = ref(false);
const refreshing = ref(false);

const mode = ref<"list" | "editor">("list");
const editorProfileId = ref<number | null>(null);
const editorKey = ref(0);

const filters = reactive({ query: "", status: "all" });

const importOpen = ref(false);
const importText = ref("");
const importFilename = ref("");
const importError = ref("");
const importing = ref(false);
const importFileInput = ref<HTMLInputElement | null>(null);

const pendingDelete = ref<RuleProfileSummary | null>(null);
const deleting = ref(false);

const STATUS_OPTIONS = computed(() => [
  { value: "all", label: t("全部状态") },
  { value: "published", label: t("已发布") },
  { value: "draft", label: t("草稿") },
  { value: "offline", label: t("已下线") },
  { value: "disabled", label: t("已停用") },
]);

const columns = computed<DataTableColumn<RuleProfileSummary>[]>(() => [
  {
    key: "name",
    label: t("规则方案"),
    minWidth: 230,
    tabletMinWidth: 190,
    grow: 1.7,
  },
  {
    key: "status",
    label: t("状态"),
    width: 176,
    tabletWidth: 160,
    maxWidth: 210,
    grow: 0.3,
  },
  {
    key: "content",
    label: t("内容"),
    width: 196,
    maxWidth: 230,
    grow: 0.35,
    thClass: "hidden lg:table-cell",
    tdClass: "hidden whitespace-nowrap lg:table-cell",
  },
  {
    key: "access",
    label: t("访问"),
    width: 156,
    maxWidth: 190,
    grow: 0.3,
    thClass: "hidden xl:table-cell",
    tdClass: "hidden whitespace-nowrap xl:table-cell",
  },
  {
    key: "updated",
    label: t("更新时间"),
    width: 176,
    maxWidth: 204,
    grow: 0.3,
    thClass: "hidden lg:table-cell",
    tdClass: "hidden whitespace-nowrap lg:table-cell",
  },
  {
    key: "actions",
    label: t("操作"),
    align: "right",
    fixed: "right",
    width: 164,
    tabletWidth: 158,
    maxWidth: 184,
    grow: 0.05,
  },
]);

const hasFilters = computed(
  () => filters.query.trim().length > 0 || filters.status !== "all",
);

const filteredProfiles = computed(() => {
  const query = filters.query.trim().toLowerCase();
  return profiles.value.filter((profile) => {
    if (filters.status !== "all" && profile.status !== filters.status) return false;
    if (!query) return true;
    return [profile.name, profile.description, profile.token, profile.links.ini]
      .join("\n")
      .toLowerCase()
      .includes(query);
  });
});

const summary = computed(() => ({
  total: profiles.value.length,
  published: profiles.value.filter((item) => item.status === "published").length,
  pending: profiles.value.filter(
    (item) =>
      item.status === "draft" ||
      item.status === "offline" ||
      (item.status === "published" && item.hasUnpublishedChanges),
  ).length,
  access: profiles.value.reduce((sum, item) => sum + item.accessCount, 0),
}));

const emptyTitle = computed(() =>
  hasFilters.value ? t("没有匹配的规则方案") : t("还没有转换规则"),
);

const emptyDescription = computed(() =>
  hasFilters.value
    ? t("调整搜索关键词或状态筛选，或新建规则方案。")
    : t("新建规则方案，编写策略组与分流规则，发布为远程配置或 Clash 规则集。"),
);

function errorMessage(err: unknown, fallback = t("未知错误")) {
  return err instanceof Error ? err.message : fallback;
}

function statusLabel(status: RuleProfileStatus) {
  switch (status) {
    case "published":
      return t("已发布");
    case "offline":
      return t("已下线");
    case "disabled":
      return t("已停用");
    default:
      return t("草稿");
  }
}

function statusClass(status: RuleProfileStatus) {
  if (status === "published") return "st-pill--ok";
  if (status === "offline") return "st-pill--warn";
  if (status === "disabled") return "st-pill--danger";
  return "";
}

function fullLink(profile: RuleProfileSummary) {
  const base = publicBase.value.trim().replace(/\/+$/, "");
  return base ? `${base}${profile.links.ini}` : profile.links.ini;
}

function copyKey(profile: RuleProfileSummary) {
  return `rule-profile:${profile.id}`;
}

async function loadProfiles(silent = false) {
  if (!silent) loading.value = true;
  try {
    const [res, settings] = await Promise.all([
      api.ruleProfiles(),
      api.getSettings().catch(() => null),
    ]);
    profiles.value = res.items;
    publicBase.value = res.publicBaseUrl || "";
    defaultContent.value = res.defaultContent ?? null;
    if (settings) publicRulesEnabled.value = settings.publicRulesEnabled !== false;
  } catch (err) {
    if (!silent) {
      emit("notify", t("加载转换规则失败：{reason}", { reason: errorMessage(err) }), "err");
    }
  } finally {
    if (!silent) {
      loading.value = false;
      ready.value = true;
    }
  }
}

async function refresh() {
  if (refreshing.value) return;
  refreshing.value = true;
  try {
    await loadProfiles(true);
  } finally {
    refreshing.value = false;
  }
}

function resetFilters() {
  filters.query = "";
  filters.status = "all";
}

function openCreate() {
  editorProfileId.value = null;
  editorKey.value += 1;
  mode.value = "editor";
}

function openEdit(profile: RuleProfileSummary) {
  editorProfileId.value = profile.id;
  editorKey.value += 1;
  mode.value = "editor";
}

function backToList() {
  mode.value = "list";
  editorProfileId.value = null;
  void loadProfiles(true);
}

function forwardDirty(dirty: boolean, count: number) {
  emit("dirtyChange", dirty, count);
}

async function copyRuleLink(profile: RuleProfileSummary) {
  const value = fullLink(profile);
  try {
    await copyToClipboard(value);
    markCopied(copyKey(profile));
    emit("notify", t("已复制规则配置地址"), "ok");
  } catch {
    emit("notify", t("复制失败，请手动复制"), "err");
  }
}

async function confirmDelete() {
  const target = pendingDelete.value;
  if (!target || deleting.value) return;
  deleting.value = true;
  try {
    await api.deleteRuleProfile(target.id);
    pendingDelete.value = null;
    emit("notify", t("已删除规则方案「{name}」", { name: target.name }), "ok");
    await loadProfiles(true);
  } catch (err) {
    emit("notify", t("删除失败：{reason}", { reason: errorMessage(err) }), "err");
  } finally {
    deleting.value = false;
  }
}

function openImport() {
  importText.value = "";
  importFilename.value = "";
  importError.value = "";
  importOpen.value = true;
}

function triggerImportFile() {
  importFileInput.value?.click();
}

async function onImportFileChange(event: Event) {
  const input = event.target as HTMLInputElement | null;
  const file = input?.files?.[0];
  if (input) input.value = "";
  if (!file) return;
  if (file.size > 4 * 1024 * 1024) {
    importError.value = t("导入文件不能超过 4 MB");
    return;
  }
  try {
    importText.value = await file.text();
    importFilename.value = file.name;
    importError.value = "";
  } catch {
    importError.value = t("读取导入文件失败");
  }
}

async function submitImport() {
  if (importing.value) return;
  importError.value = "";
  const raw = importText.value.trim();
  if (!raw) {
    importError.value = t("导入内容为空");
    return;
  }
  importing.value = true;
  try {
    const detail = await api.importRuleProfile({
      content: raw,
      filename: importFilename.value.trim() || undefined,
    });
    importOpen.value = false;
    editorProfileId.value = detail.id;
    editorKey.value += 1;
    mode.value = "editor";
    emit(
      "notify",
      t("已导入规则方案「{name}」（草稿，发布后生效）", { name: detail.name }),
      "ok",
    );
    void loadProfiles(true);
  } catch (err) {
    importError.value = errorMessage(err, t("导入规则方案失败"));
  } finally {
    importing.value = false;
  }
}

onMounted(() => {
  void loadProfiles();
});
</script>

<template>
  <div
    class="st-page"
    :class="{ 'st-page--fill st-page--list': mode === 'list', 'st-rule-editor-host': mode === 'editor' }"
  >
    <UiPageLoading v-if="!ready" :label="t('正在加载转换规则...')" />
    <template v-else-if="mode === 'list'">
      <section v-if="!publicRulesEnabled" class="st-service-banner" role="status">
        <div class="st-service-banner-main">
          <span class="st-head-icon st-head-icon--amber"><CircleAlert class="h-3.5 w-3.5" /></span>
          <div class="min-w-0">
            <h3 class="st-service-banner-title">{{ t("规则发布已关闭") }}</h3>
            <p class="st-service-banner-desc">
              {{ t("所有 /rules/* 公开链接（包括已发布方案）均返回 404，公开页也不再展示「本站规则」分组；草稿与发布快照仍会保留。") }}
            </p>
          </div>
        </div>
        <UiButton variant="quiet" size="sm" @click="emit('openPublicSettings', 'services')">
          {{ t("查看公开服务配置") }}
        </UiButton>
      </section>

      <section class="st-card flex flex-wrap items-start justify-between gap-3 p-4">
        <div class="st-card-head-main items-start">
          <span class="st-head-icon st-head-icon--blue"><ListChecks class="h-3.5 w-3.5" /></span>
          <div class="min-w-0">
            <h2 class="st-card-title">{{ t("转换规则") }}</h2>
            <p class="st-card-meta">
              {{ t("编写策略组与分流规则，发布为 subconverter 远程配置（/rules/<token>.ini）或 Clash 规则集（.yaml / .list），支持草稿、预览、命中测试与导出。") }}
            </p>
          </div>
        </div>
        <div class="flex w-full flex-wrap items-center gap-2 sm:w-auto sm:justify-end">
          <UiButton :disabled="refreshing" variant="quiet" size="sm" @click="refresh">
            <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': refreshing }" />
            {{ t("刷新") }}
          </UiButton>
          <UiButton variant="quiet" size="sm" @click="openImport">
            <Upload class="h-3.5 w-3.5" />
            {{ t("导入规则") }}
          </UiButton>
          <UiButton variant="primary" size="sm" @click="openCreate">
            <Plus class="h-3.5 w-3.5" />
            {{ t("新建规则方案") }}
          </UiButton>
        </div>
      </section>

      <div class="grid grid-cols-2 gap-3 lg:grid-cols-4">
        <div class="st-card flex items-center gap-3 p-3.5">
          <span class="st-head-icon st-head-icon--violet"><ListChecks class="h-3.5 w-3.5" /></span>
          <div class="min-w-0">
            <p class="text-[11px] text-ink-3">{{ t("规则方案") }}</p>
            <p class="mono text-[18px] font-semibold leading-tight text-ink">{{ summary.total }}</p>
          </div>
        </div>
        <div class="st-card flex items-center gap-3 p-3.5">
          <span class="st-head-icon st-head-icon--green"><CheckCircle2 class="h-3.5 w-3.5" /></span>
          <div class="min-w-0">
            <p class="text-[11px] text-ink-3">{{ t("已发布") }}</p>
            <p class="mono text-[18px] font-semibold leading-tight text-ink">{{ summary.published }}</p>
          </div>
        </div>
        <div class="st-card flex items-center gap-3 p-3.5">
          <span class="st-head-icon st-head-icon--amber"><Pencil class="h-3.5 w-3.5" /></span>
          <div class="min-w-0">
            <p class="text-[11px] text-ink-3">{{ t("待发布") }}</p>
            <p class="mono text-[18px] font-semibold leading-tight text-ink">{{ summary.pending }}</p>
          </div>
        </div>
        <div class="st-card flex items-center gap-3 p-3.5">
          <span class="st-head-icon st-head-icon--blue"><RefreshCw class="h-3.5 w-3.5" /></span>
          <div class="min-w-0">
            <p class="text-[11px] text-ink-3">{{ t("累计拉取") }}</p>
            <p class="mono text-[18px] font-semibold leading-tight text-ink">{{ summary.access }}</p>
          </div>
        </div>
      </div>

      <section class="st-card p-3.5">
        <div class="flex flex-wrap items-end gap-2">
          <label class="st-filter-field min-w-0 flex-1 basis-full sm:basis-[240px]">
            <span class="st-filter-label">{{ t("搜索") }}</span>
            <el-input
              v-model="filters.query"
              clearable
              :placeholder="t('方案名称、说明或令牌')"
              :aria-label="t('搜索规则方案')"
            >
              <template #prefix><Search class="h-3.5 w-3.5" /></template>
            </el-input>
          </label>
          <div class="st-filter-field w-[132px] shrink-0">
            <span class="st-filter-label">{{ t("状态") }}</span>
            <UiSelect v-model="filters.status" :options="STATUS_OPTIONS" :aria-label="t('按状态筛选')" />
          </div>
          <div class="flex items-center gap-2 pb-0.5">
            <UiButton v-if="hasFilters" variant="ghost" size="sm" @click="resetFilters">
              {{ t("清空筛选") }}
            </UiButton>
            <span class="text-[11.5px] text-ink-3">{{ t("共 {count} 项", { count: filteredProfiles.length }) }}</span>
          </div>
        </div>
      </section>

      <div class="st-card st-table-card overflow-hidden">
        <DataTable
          :columns="columns"
          :rows="filteredProfiles"
          :row-key="(row) => row.id"
          :label="t('转换规则列表')"
          :loading="loading && profiles.length === 0"
          :skeleton-rows="4"
          :empty="!loading && filteredProfiles.length === 0"
          fill
          clickable-rows
          row-class="group"
          column-resize-key="rule-profiles"
          @row-click="openEdit"
        >
          <template #cell-name="{ row }">
            <div class="min-w-0">
              <div class="flex min-w-0 items-center gap-1.5">
                <span class="break-words text-[13px] font-semibold text-ink">{{ row.name }}</span>
              </div>
              <div v-if="row.description" class="mt-1 line-clamp-2 text-[11.5px] leading-relaxed text-ink-3" :title="row.description">
                {{ row.description }}
              </div>
              <div v-else class="mt-1 text-[11.5px] text-ink-3">{{ t("未填写说明") }}</div>
              <code class="mono mt-1 block break-all text-[11px] leading-relaxed text-ink-3">{{ row.links.ini }}</code>
            </div>
          </template>
          <template #cell-status="{ row }">
            <div class="flex flex-wrap items-center gap-1.5">
              <el-tag class="st-pill st-pill--dot" :class="statusClass(row.status)">{{ statusLabel(row.status) }}</el-tag>
              <el-tag v-if="row.status === 'published' && row.hasUnpublishedChanges" class="st-pill st-pill--warn">
                {{ t("有未发布修改") }}
              </el-tag>
              <el-tag v-if="row.errorCount > 0" class="st-pill st-pill--danger">
                {{ t("{count} 个错误", { count: row.errorCount }) }}
              </el-tag>
              <el-tag v-else-if="row.warningCount > 0" class="st-pill st-pill--warn">
                {{ t("{count} 条提示", { count: row.warningCount }) }}
              </el-tag>
            </div>
          </template>
          <template #cell-content="{ row }">
            <div class="text-[12px] leading-relaxed text-ink">
              {{ t("{rules} 条规则 · {groups} 个策略组", { rules: row.ruleCount, groups: row.proxyGroupCount }) }}
            </div>
            <div class="mt-1 text-[11.5px] text-ink-3">
              {{ row.ruleProviderCount > 0 ? t("{count} 个规则集引用", { count: row.ruleProviderCount }) : t("无外部规则集") }}
            </div>
          </template>
          <template #cell-access="{ row }">
            <div class="mono text-[13px] font-medium text-ink">{{ t("{count} 次", { count: row.accessCount }) }}</div>
            <div class="mt-1 whitespace-nowrap text-[11.5px] text-ink-3">
              {{ row.lastAccessAt ? formatTime(row.lastAccessAt) : t("尚未拉取") }}
            </div>
          </template>
          <template #cell-updated="{ row }">
            <div class="mono text-[12px] text-ink">{{ formatFullTime(row.updatedAt) }}</div>
            <div v-if="row.revision > 0" class="mt-1 text-[11.5px] text-ink-3">
              {{ t("已发布版本 {revision}", { revision: row.revision }) }}
            </div>
          </template>
          <template #cell-actions="{ row }">
            <div class="st-table-cell-actions">
              <UiButton
                variant="quiet"
                size="sm"
                :title="t('编辑规则方案')"
                :aria-label="t('编辑规则方案')"
                @click.stop="openEdit(row)"
              >
                <Pencil class="h-3.5 w-3.5" />
                {{ t("编辑") }}
              </UiButton>
              <UiButton
                variant="ghost"
                size="sm"
                icon-only
                :title="isCopied(copyKey(row)) ? t('已复制规则配置地址') : t('复制规则配置地址')"
                :aria-label="isCopied(copyKey(row)) ? t('已复制规则配置地址') : t('复制规则配置地址')"
                @click.stop="copyRuleLink(row)"
              >
                <Check v-if="isCopied(copyKey(row))" class="h-3.5 w-3.5" />
                <Copy v-else class="h-3.5 w-3.5" />
              </UiButton>
              <UiButton
                variant="danger-quiet"
                size="sm"
                icon-only
                :title="t('删除规则方案')"
                :aria-label="t('删除规则方案')"
                @click.stop="pendingDelete = row"
              >
                <Trash2 class="h-3.5 w-3.5" />
              </UiButton>
            </div>
          </template>
          <template #mobile="{ row }">
            <MobileCard clickable :aria-label="t('编辑规则方案')" @click="openEdit(row)">
              <template #title>
                <el-tag class="st-pill st-pill--dot" :class="statusClass(row.status)">{{ statusLabel(row.status) }}</el-tag>
                <span class="break-words">{{ row.name }}</span>
              </template>
              <template #aside>
                <el-tag v-if="row.hasUnpublishedChanges" class="st-pill st-pill--warn">{{ t("有未发布修改") }}</el-tag>
              </template>
              <template #subtitle>{{ row.description || t("未填写说明") }}</template>
              <code class="st-mcard-url mono" :title="fullLink(row)">{{ row.links.ini }}</code>
              <div class="st-mcard-facts">
                <span class="st-mcard-facts__item">
                  {{ t("规则 {rules} · 策略组 {groups}", { rules: row.ruleCount, groups: row.proxyGroupCount }) }}
                </span>
                <span class="st-mcard-facts__item">
                  {{ t("版本 {revision}", { revision: row.revision }) }}
                </span>
                <span class="st-mcard-facts__item">
                  {{ t("访问 {count} 次", { count: row.accessCount }) }}
                </span>
                <span class="st-mcard-facts__item">
                  {{ t("更新") }} <span class="mono">{{ formatTime(row.updatedAt) }}</span>
                </span>
                <span v-if="row.errorCount > 0" class="st-mcard-facts__item text-danger">
                  {{ t("{count} 个错误", { count: row.errorCount }) }}
                </span>
              </div>
              <template #footer>
                <div class="flex w-full items-center gap-1.5">
                  <UiButton
                    variant="quiet"
                    size="sm"
                    class="min-h-[36px]"
                    :title="t('编辑规则方案')"
                    :aria-label="t('编辑规则方案')"
                    @click.stop="openEdit(row)"
                  >
                    <Pencil class="h-3.5 w-3.5" />
                    {{ t("编辑") }}
                  </UiButton>
                  <UiButton
                    variant="ghost"
                    size="sm"
                    icon-only
                    class="ml-auto min-h-[36px] min-w-[36px]"
                    :title="isCopied(copyKey(row)) ? t('已复制规则配置地址') : t('复制规则配置地址')"
                    :aria-label="isCopied(copyKey(row)) ? t('已复制规则配置地址') : t('复制规则配置地址')"
                    @click.stop="copyRuleLink(row)"
                  >
                    <Check v-if="isCopied(copyKey(row))" class="h-3.5 w-3.5" />
                    <Copy v-else class="h-3.5 w-3.5" />
                  </UiButton>
                  <UiButton
                    variant="danger-quiet"
                    size="sm"
                    icon-only
                    class="min-h-[36px] min-w-[36px]"
                    :title="t('删除规则方案')"
                    :aria-label="t('删除规则方案')"
                    @click.stop="pendingDelete = row"
                  >
                    <Trash2 class="h-3.5 w-3.5" />
                  </UiButton>
                </div>
              </template>
            </MobileCard>
          </template>
          <template #empty>
            <EmptyState :icon="ListChecks" :title="emptyTitle" :description="emptyDescription">
              <div class="flex flex-wrap items-center justify-center gap-2">
                <UiButton v-if="hasFilters" variant="quiet" size="sm" @click="resetFilters">
                  {{ t("清空筛选") }}
                </UiButton>
                <template v-else>
                  <UiButton variant="quiet" size="sm" @click="openImport">
                    <Upload class="h-3.5 w-3.5" />
                    {{ t("导入规则") }}
                  </UiButton>
                  <UiButton variant="primary" size="sm" @click="openCreate">
                    <Plus class="h-3.5 w-3.5" />
                    {{ t("新建规则方案") }}
                  </UiButton>
                </template>
              </div>
            </EmptyState>
          </template>
        </DataTable>
      </div>
    </template>

    <RuleEditorView
      v-else
      :key="editorKey"
      :profile-id="editorProfileId"
      :default-content="defaultContent"
      :public-rules-enabled="publicRulesEnabled"
      @back="backToList"
      @notify="(msg, tone) => emit('notify', msg, tone)"
      @dirty-change="forwardDirty"
    />

    <UiDialog
      :open="importOpen"
      :title="t('导入规则方案')"
      :description="t('支持本页导出的 JSON 备份、subconverter INI（如 CM / ACL4SSR 配置）、Clash YAML 配置，或直接粘贴远程配置 URL；导入后保存为未发布草稿。')"
      size="lg"
      @update:open="(value) => !value && (importOpen = false)"
    >
      <div class="space-y-3">
        <div class="flex flex-wrap items-center gap-2">
          <UiButton variant="quiet" size="sm" :disabled="importing" @click="triggerImportFile">
            <Upload class="h-3.5 w-3.5" />
            {{ t("选择规则文件") }}
          </UiButton>
          <input
            ref="importFileInput"
            class="hidden"
            type="file"
            accept=".json,.ini,.yaml,.yml,.txt,.conf,.list,application/json,text/plain,text/yaml,application/yaml"
            @change="onImportFileChange"
          />
          <span class="text-[11.5px] text-ink-3">{{ t("也可以直接粘贴 JSON、INI、YAML 内容或远程配置 URL") }}</span>
        </div>
        <el-input
          v-model="importText"
          type="textarea"
          :rows="12"
          class="mono"
          spellcheck="false"
          :placeholder="t('粘贴 JSON、subconverter INI、Clash YAML 或配置 URL')"
          :aria-label="t('规则方案导入内容')"
          @input="importFilename = ''"
        />
        <el-alert v-if="importError" :title="importError" type="error" :closable="false" show-icon class="st-el-alert" />
      </div>
      <template #footer>
        <UiButton variant="quiet" size="sm" :disabled="importing" @click="importOpen = false">{{ t("取消") }}</UiButton>
        <UiButton variant="primary" size="sm" :loading="importing" :disabled="!importText.trim()" @click="submitImport">
          {{ t("导入并编辑") }}
        </UiButton>
      </template>
    </UiDialog>

    <ConfirmDialog
      :open="pendingDelete !== null"
      :title="t('删除规则方案')"
      :message="pendingDelete ? t('确认删除规则方案「{name}」吗？公开链接与草稿都会立即删除，且无法恢复。', { name: pendingDelete.name }) : ''"
      :confirm-label="t('删除方案')"
      :loading="deleting"
      @update:open="(value) => !value && (pendingDelete = null)"
      @confirm="confirmDelete"
    />
  </div>
</template>

<style scoped>
@media (min-width: 1024px) {
  .st-rule-editor-host {
    flex: 1 1 0;
    min-height: 0;
  }
}
</style>
