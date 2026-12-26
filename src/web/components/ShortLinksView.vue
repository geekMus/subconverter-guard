<script setup lang="ts">
import { t } from "@shared/i18n";
import { ruleAwareDisplayUrl } from "@shared/remoteConfig";
import type { RuntimeSettings, ShortLinkRecord, ShortLinkUpdateInput } from "@shared/types";
import {
  Check,
  ChevronRight,
  CircleAlert,
  Copy,
  Eye,
  Link2,
  Lock,
  Plus,
  RefreshCw,
  RotateCcw,
  Search,
  Settings,
  Trash2,
} from "lucide-vue-next";
import { computed, onBeforeUnmount, onMounted, reactive, ref } from "vue";
import { api } from "../api";
import { copyToClipboard } from "../clipboard";
import { useCopyFeedback } from "../composables/useCopyFeedback";
import { isMaskedUrl, STAR_STATUS_EVENT, URL_MASK_EVENT, useStarStatus } from "../composables/useStarStatus";
import { formatFullTime, formatTime } from "../format";
import { DEFAULT_SETTINGS } from "../settingsDefaults";
import { useTableColumns } from "../tableColumns";
import { useTablePageSize } from "../tablePageSize";
import ConfirmDialog from "./ui/ConfirmDialog.vue";
import DataTable from "./ui/DataTable.vue";
import EmptyState from "./ui/EmptyState.vue";
import MobileCard from "./ui/MobileCard.vue";
import TableColumnFilter from "./ui/TableColumnFilter.vue";
import UiButton from "./ui/UiButton.vue";
import UiDialog from "./ui/UiDialog.vue";
import UiPageLoading from "./ui/UiPageLoading.vue";
import UiPagination from "./ui/UiPagination.vue";
import UiSelect from "./ui/UiSelect.vue";
import UiSwitch from "./ui/UiSwitch.vue";
import type { DataTableColumn } from "./ui/dataTable";

const emit = defineEmits<{
  notify: [msg: string, tone?: "ok" | "err"];
  openPublicSettings: [section?: "services" | "shortlink" | "base-url"];
}>();

const { isCopied, markCopied } = useCopyFeedback();
const { unlockSubscriptionUrls } = useStarStatus();

function unlockMaskedUrls() {
  void unlockSubscriptionUrls((msg, tone) => emit("notify", msg, tone));
}

function shortCopyKey(link: ShortLinkRecord): string {
  return `short-link:${link.id}:short`;
}

function targetCopyKey(link: ShortLinkRecord): string {
  return `short-link:${link.id}:target`;
}

const STATUS_FILTERS = computed(() => [
  { value: "all", label: t("全部状态") },
  { value: "active", label: t("有效") },
  { value: "expired", label: t("已过期") },
  { value: "disabled", label: t("已禁用") },
]);

const shortLinkColumnsAll = computed<DataTableColumn<ShortLinkRecord>[]>(() => [
  {
    key: "code",
    label: t("短链"),
    fixed: "left",
    width: 152,
    tabletWidth: 140,
    mobileMinWidth: 132,
    maxWidth: 172,
    grow: 0.06,
  },
  {
    key: "target",
    label: t("转换链接"),
    minWidth: 240,
    tabletMinWidth: 170,
    grow: 4.0,
    tdClass: "min-w-0",
  },
  {
    key: "status",
    label: t("状态"),
    width: 140,
    tabletWidth: 136,
    maxWidth: 152,
    grow: 0.05,
    mobileWidth: 96,
  },
  {
    key: "expiry",
    label: t("到期时间"),
    width: 172,
    tabletWidth: 148,
    maxWidth: 184,
    grow: 0.05,
    tdClass: "whitespace-nowrap",
  },
  {
    key: "access",
    label: t("访问"),
    width: 128,
    tabletWidth: 120,
    maxWidth: 142,
    grow: 0.05,
    defaultHidden: true,
    tdClass: "whitespace-nowrap",
  },
  {
    key: "createdAt",
    label: t("创建时间"),
    width: 168,
    tabletWidth: 150,
    maxWidth: 180,
    grow: 0.04,
    defaultHidden: true,
    tdClass: "mono whitespace-nowrap text-[11.5px] text-ink-3",
  },
  {
    key: "actions",
    label: t("操作"),
    align: "right",
    fixed: "right",
    width: 176,
    tabletWidth: 164,
    maxWidth: 184,
    grow: 0.03,
    mobileWidth: 86,
  },
]);

const {
  visibleColumns: columns,
  hiddenColumns: shortLinkHiddenColumns,
  toggleColumn: toggleShortLinkColumn,
  resetColumns: resetShortLinkColumns,
  isDefaultColumns: shortLinkColumnsDefault,
} = useTableColumns("shortlinks", shortLinkColumnsAll);

const settings = ref<RuntimeSettings | null>(null);
const shortLinkActive = computed(() =>
  Boolean(settings.value && settings.value.shortLinkEnabled && settings.value.publicConvertEnabled),
);
const shortLinkDisabledReason = computed(() => {
  if (!settings.value) return "";
  if (!settings.value.shortLinkEnabled) {
    return t("短链服务已关闭：/d/* 与公开创建接口均返回 404，已有短链保留但暂不可访问");
  }
  if (!settings.value.publicConvertEnabled) {
    return t("订阅转换接口已关闭：短链服务不可用，/d/* 与公开创建接口均返回 404");
  }
  if (!settings.value.publicPageEnabled) {
    return t("公开页已关闭：公开创建接口返回 404，已有短链仍可访问");
  }
  return "";
});
const shortLinkStatusText = computed(() => {
  if (!settings.value) return "—";
  if (!shortLinkActive.value) {
    return settings.value.shortLinkEnabled ? t("不可用") : t("已关闭");
  }
  return settings.value.publicPageEnabled ? t("已开启") : t("部分可用");
});
const nowMs = ref(Date.now());
const filters = reactive({ query: "", status: "all" });
const appliedFilters = reactive({ query: "", status: "all" });
const items = ref<ShortLinkRecord[]>([]);
const total = ref(0);
const page = ref(1);
const pageSize = useTablePageSize();
const loading = ref(true);
const ready = ref(false);
const togglingIds = reactive(new Set<number>());
let loadSeq = 0;
let clockTimer: number | undefined;

const publicBase = computed(() =>
  (settings.value?.publicBaseUrl || settings.value?.shortLinkPublicBaseUrl || "")
    .trim()
    .replace(/\/+$/, ""),
);

const emptyText = computed(() =>
  appliedFilters.query || appliedFilters.status !== "all"
    ? t("当前筛选条件下暂无短链")
    : t("暂无短链"),
);

function statusOf(link: ShortLinkRecord): "active" | "expired" | "disabled" {
  if (!link.enabled) return "disabled";
  if (link.expiresAt <= nowMs.value) return "expired";
  return "active";
}

function statusLabel(link: ShortLinkRecord): string {
  const status = statusOf(link);
  if (status === "active") return t("有效");
  if (status === "expired") return t("已过期");
  return t("已禁用");
}

function statusClass(link: ShortLinkRecord): string {
  const status = statusOf(link);
  if (status === "active") return "st-pill--ok";
  if (status === "expired") return "st-pill--warn";
  return "";
}

function statusTextClass(link: ShortLinkRecord): string {
  const status = statusOf(link);
  if (status === "active") return "text-ok";
  if (status === "expired") return "text-warn";
  return "text-ink-3";
}

function remainingText(link: ShortLinkRecord): string {
  const status = statusOf(link);
  if (status === "disabled") return t("已禁用");
  const diff = link.expiresAt - nowMs.value;
  if (diff <= 0) return t("已过期");
  const days = Math.floor(diff / 86_400_000);
  const hours = Math.floor((diff % 86_400_000) / 3_600_000);
  if (days > 0) return t("剩余 {days} 天", { days });
  if (hours > 0) return t("剩余 {hours} 小时", { hours });
  const minutes = Math.max(1, Math.floor(diff / 60_000));
  return t("剩余 {minutes} 分钟", { minutes });
}

function shortUrlOf(link: ShortLinkRecord): string {
  return `${publicBase.value}/d/${link.code}`;
}

function targetUrlOf(link: ShortLinkRecord): string {
  return `${publicBase.value}${link.targetPath}`;
}

function targetDisplayUrlOf(link: ShortLinkRecord): string {
  return ruleAwareDisplayUrl(targetUrlOf(link));
}

async function copyValue(text: string, label: string, key: string) {
  try {
    await copyToClipboard(text);
    markCopied(key);
    emit("notify", t("{label}已复制", { label }), "ok");
  } catch {
    emit("notify", t("复制失败，请手动复制"), "err");
  }
}

function copyShortLink(link: ShortLinkRecord) {
  void copyValue(shortUrlOf(link), t("短链地址"), shortCopyKey(link));
}

function copyTargetLink(link: ShortLinkRecord) {
  void copyValue(targetUrlOf(link), t("转换链接"), targetCopyKey(link));
}

async function loadSettings() {
  try {
    settings.value = { ...DEFAULT_SETTINGS, ...(await api.getSettings()) };
  } catch {
    settings.value = null;
  }
}

async function load() {
  const seq = ++loadSeq;
  loading.value = true;
  try {
    const result = await api.shortLinks({
      query: appliedFilters.query,
      status: appliedFilters.status === "all" ? "" : appliedFilters.status,
      page: page.value,
      pageSize: pageSize.value,
    });
    if (seq !== loadSeq) return;
    if (result.items.length === 0 && page.value > 1 && result.total > 0) {
      page.value = Math.max(1, Math.ceil(result.total / Math.max(1, pageSize.value)));
      await load();
      return;
    }
    items.value = result.items;
    if (selected.value) {
      const matched = result.items.find((item) => item.id === selected.value!.id);
      if (matched) selected.value = matched;
    }
    total.value = result.total;
    page.value = result.page;
    pageSize.value = result.pageSize;
  } catch (err) {
    if (seq === loadSeq) {
      emit(
        "notify",
        t("加载短链失败：{reason}", {
          reason: err instanceof Error ? err.message : t("未知错误"),
        }),
        "err",
      );
    }
  } finally {
    if (seq === loadSeq) {
      loading.value = false;
      ready.value = true;
    }
  }
}

function applyFilters() {
  appliedFilters.query = filters.query.trim();
  appliedFilters.status = filters.status;
  page.value = 1;
  void load();
}

function resetFilters() {
  filters.query = "";
  filters.status = "all";
  appliedFilters.query = "";
  appliedFilters.status = "all";
  page.value = 1;
  void load();
}

function onPageChange(next: number) {
  page.value = next;
  void load();
}

function onPageSizeChange(next: number) {
  pageSize.value = next;
  page.value = 1;
  void load();
}

// Create dialog
const createOpen = ref(false);
const createError = ref("");
const creating = ref(false);
const createForm = reactive({
  targetPath: "",
  code: "",
  note: "",
  ttlDays: 90,
});

function openCreate() {
  createError.value = "";
  createForm.targetPath = "";
  createForm.code = "";
  createForm.note = "";
  createForm.ttlDays = settings.value?.shortLinkDefaultTtlDays ?? 90;
  createOpen.value = true;
}

async function submitCreate() {
  if (creating.value) return;
  const targetPath = createForm.targetPath.trim();
  if (!targetPath) {
    createError.value = t("请填写目标转换链接");
    return;
  }
  if (!Number.isInteger(createForm.ttlDays) || createForm.ttlDays < 1 || createForm.ttlDays > 3650) {
    createError.value = t("有效期需为 1-3650 天的整数");
    return;
  }
  createError.value = "";
  creating.value = true;
  try {
    const link = await api.createShortLink({
      targetPath,
      code: createForm.code.trim() || undefined,
      note: createForm.note.trim() || undefined,
      ttlDays: createForm.ttlDays,
    });
    createOpen.value = false;
    page.value = 1;
    await load();
    emit("notify", t("短链 /d/{code} 已创建", { code: link.code }), "ok");
  } catch (err) {
    const reason = err instanceof Error ? err.message : t("短链创建失败");
    emit("notify", t("创建失败：{reason}", { reason }), "err");
  } finally {
    creating.value = false;
  }
}

// Detail / edit dialog
const selected = ref<ShortLinkRecord | null>(null);
const detailOpen = ref(false);
const editError = ref("");
const savingEdit = ref(false);
const renewing = ref(false);
const editForm = reactive({ note: "", ttlDays: 90, enabled: true });

function syncEditForm(link: ShortLinkRecord) {
  editForm.note = link.note;
  editForm.ttlDays = link.ttlDays;
  editForm.enabled = link.enabled;
  editError.value = "";
}

function openDetail(link: ShortLinkRecord) {
  selected.value = link;
  syncEditForm(link);
  detailOpen.value = true;
}

function closeDetail() {
  if (savingEdit.value || renewing.value) return;
  detailOpen.value = false;
}

function onDetailOpenChange(open: boolean) {
  if (open) {
    detailOpen.value = true;
  } else {
    closeDetail();
  }
}

// 等待关闭过渡结束再清空详情数据，避免关闭动画中内容提前消失
function onDetailClosed() {
  if (!detailOpen.value) selected.value = null;
}

function replaceLink(updated: ShortLinkRecord) {
  const idx = items.value.findIndex((item) => item.id === updated.id);
  if (idx !== -1) items.value[idx] = updated;
  if (selected.value?.id === updated.id) {
    selected.value = updated;
    syncEditForm(updated);
  }
}

async function toggleLink(link: ShortLinkRecord) {
  if (togglingIds.has(link.id)) return;
  togglingIds.add(link.id);
  try {
    const updated = await api.updateShortLink(link.id, { enabled: !link.enabled });
    replaceLink(updated);
    emit("notify", updated.enabled ? t("短链已启用") : t("短链已禁用"), "ok");
  } catch (err) {
    emit(
      "notify",
      t("操作失败：{reason}", {
        reason: err instanceof Error ? err.message : t("未知错误"),
      }),
      "err",
    );
  } finally {
    togglingIds.delete(link.id);
  }
}

async function saveEdit() {
  const current = selected.value;
  if (!current || savingEdit.value) return;
  if (!Number.isInteger(editForm.ttlDays) || editForm.ttlDays < 1 || editForm.ttlDays > 3650) {
    editError.value = t("有效期需为 1-3650 天的整数");
    return;
  }
  const patch: ShortLinkUpdateInput = {};
  const nextNote = editForm.note.trim();
  if (nextNote !== current.note) patch.note = nextNote;
  if (editForm.ttlDays !== current.ttlDays) patch.ttlDays = editForm.ttlDays;
  if (editForm.enabled !== current.enabled) patch.enabled = editForm.enabled;
  if (Object.keys(patch).length === 0) {
    editError.value = t("没有需要保存的更改");
    return;
  }
  savingEdit.value = true;
  editError.value = "";
  try {
    const updated = await api.updateShortLink(current.id, patch);
    replaceLink(updated);
    emit("notify", t("短链已更新"), "ok");
    void load();
  } catch (err) {
    const reason = err instanceof Error ? err.message : t("短链更新失败");
    emit("notify", t("更新失败：{reason}", { reason }), "err");
  } finally {
    savingEdit.value = false;
  }
}

async function renewSelected() {
  const current = selected.value;
  if (!current || renewing.value) return;
  renewing.value = true;
  editError.value = "";
  try {
    const updated = await api.updateShortLink(current.id, { ttlDays: current.ttlDays });
    replaceLink(updated);
    emit("notify", t("已按 {days} 天续期", { days: updated.ttlDays }), "ok");
    void load();
  } catch (err) {
    const reason = err instanceof Error ? err.message : t("续期失败");
    emit("notify", t("续期失败：{reason}", { reason }), "err");
  } finally {
    renewing.value = false;
  }
}

// Delete
const pendingDelete = ref<ShortLinkRecord | null>(null);
const deleting = ref(false);

function requestDelete(link: ShortLinkRecord) {
  pendingDelete.value = link;
}

async function confirmDelete() {
  const target = pendingDelete.value;
  if (!target || deleting.value) return;
  deleting.value = true;
  try {
    await api.deleteShortLink(target.id);
    if (selected.value?.id === target.id) {
      if (detailOpen.value) detailOpen.value = false;
      else selected.value = null;
    }
    pendingDelete.value = null;
    emit("notify", t("短链已删除"), "ok");
    if (items.value.length === 1 && page.value > 1) page.value -= 1;
    await load();
  } catch (err) {
    emit(
      "notify",
      t("删除失败：{reason}", {
        reason: err instanceof Error ? err.message : t("未知错误"),
      }),
      "err",
    );
  } finally {
    deleting.value = false;
  }
}

defineExpose({ reload: load });

function handleVisibilityRefresh() {
  void load();
}

onMounted(() => {
  window.addEventListener(URL_MASK_EVENT, handleVisibilityRefresh);
  window.addEventListener(STAR_STATUS_EVENT, handleVisibilityRefresh);
  void loadSettings();
  void load();
  clockTimer = window.setInterval(() => {
    nowMs.value = Date.now();
  }, 30_000);
});

onBeforeUnmount(() => {
  window.removeEventListener(URL_MASK_EVENT, handleVisibilityRefresh);
  window.removeEventListener(STAR_STATUS_EVENT, handleVisibilityRefresh);
  if (clockTimer !== undefined) window.clearInterval(clockTimer);
});
</script>

<template>
  <div class="st-page st-page--fill st-page--list">
    <UiPageLoading v-if="!ready" :label="t('正在加载短链...')" />
    <template v-else>
      <section class="st-card st-shortlink-summary" :aria-label="t('短链概览')">
        <div class="st-shortlink-summary-head">
          <h2 class="st-card-title">{{ t("短链概览") }}</h2>
          <UiButton variant="quiet" size="sm" @click="emit('openPublicSettings', 'shortlink')">
            <Settings class="h-3.5 w-3.5" />
            {{ t("短链设置") }}
          </UiButton>
        </div>
        <div class="st-shortlink-summary-grid">
          <div class="st-shortlink-summary-item">
            <span class="st-shortlink-summary-label">{{ t("服务状态") }}</span>
            <span class="st-shortlink-summary-value" :title="shortLinkDisabledReason || undefined">
              <span
                class="st-status-dot"
                :class="settings ? (shortLinkActive ? 'is-on' : 'is-off') : ''"
              ></span>
              {{ shortLinkStatusText }}
            </span>
          </div>
          <div class="st-shortlink-summary-item">
            <span class="st-shortlink-summary-label">{{ t("默认有效期") }}</span>
            <span class="st-shortlink-summary-value">
              {{ settings ? t("{count} 天", { count: settings.shortLinkDefaultTtlDays }) : "—" }}
            </span>
          </div>
          <div class="st-shortlink-summary-item">
            <span class="st-shortlink-summary-label">{{ t("访问续期") }}</span>
            <span class="st-shortlink-summary-value">
              {{ settings ? (settings.shortLinkSlidingRenewal ? t("自动顺延") : t("关闭")) : "—" }}
            </span>
          </div>
          <div class="st-shortlink-summary-item">
            <span class="st-shortlink-summary-label">{{ t("创建限频") }}</span>
            <span class="st-shortlink-summary-value">
              {{ settings ? t("{count} 次/分钟/IP", { count: settings.shortLinkCreatePerMinute }) : "—" }}
            </span>
          </div>
          <div class="st-shortlink-summary-item st-shortlink-summary-item--url">
            <span class="st-shortlink-summary-label">{{ t("公开访问地址") }}</span>
            <span class="st-shortlink-summary-value mono" :title="publicBase || t('未配置')">
              {{ publicBase || t("未配置") }}
            </span>
          </div>
        </div>
        <div v-if="settings && shortLinkDisabledReason" class="st-shortlink-notice" role="status">
          <span class="st-shortlink-notice-main">
            <CircleAlert class="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
            <span>{{ shortLinkDisabledReason }}</span>
          </span>
          <UiButton variant="quiet" size="sm" @click="emit('openPublicSettings', 'services')">
            {{ t("查看公开服务配置") }}
          </UiButton>
        </div>
        <div v-if="settings && !publicBase" class="st-shortlink-notice" role="status">
          <span class="st-shortlink-notice-main">
            <CircleAlert class="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
            <span>{{ t("尚未配置公开访问地址：配置公网域名后才能生成并复制可直接分享的完整短链") }}</span>
          </span>
          <UiButton variant="primary" size="sm" @click="emit('openPublicSettings', 'base-url')">
            {{ t("去配置") }}
          </UiButton>
        </div>
      </section>

      <form class="st-card st-toolbar-card st-shortlink-toolbar" @submit.prevent="applyFilters">
        <div class="flex flex-wrap items-end justify-between gap-2">
          <div class="flex w-full min-w-0 flex-wrap items-end gap-2 sm:contents">
            <label class="st-filter-field w-full min-w-0 sm:w-auto sm:min-w-[240px] sm:flex-1">
              <span class="st-filter-label">{{ t("关键词") }}</span>
              <el-input v-model="filters.query" :placeholder="t('短码、备注或目标链接')" clearable>
                <template #prefix>
                  <Search class="h-3.5 w-3.5" />
                </template>
              </el-input>
            </label>
            <div class="st-filter-field w-[132px]">
              <span class="st-filter-label">{{ t("状态") }}</span>
              <UiSelect v-model="filters.status" :options="STATUS_FILTERS" :aria-label="t('按短链状态筛选')" />
            </div>
            <div class="flex shrink-0 items-center gap-2">
              <UiButton type="submit" variant="primary" size="sm" class="px-3">{{ t("筛选") }}</UiButton>
              <UiButton variant="ghost" size="sm" class="px-2.5" @click="resetFilters">{{ t("重置") }}</UiButton>
            </div>
          </div>
          <div class="st-shortlink-actions flex w-full shrink-0 items-center justify-end gap-2 sm:ml-auto sm:w-auto">
            <TableColumnFilter
              :columns="shortLinkColumnsAll"
              :hidden="shortLinkHiddenColumns"
              :is-default="shortLinkColumnsDefault"
              @toggle="toggleShortLinkColumn"
              @reset="resetShortLinkColumns"
            />
            <UiButton :disabled="loading" variant="quiet" size="sm" @click="load">
              <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': loading }" />
              <span class="hidden sm:inline">{{ t("刷新") }}</span>
            </UiButton>
            <UiButton variant="primary" size="sm" @click="openCreate">
              <Plus class="h-3.5 w-3.5" />
              {{ t("新建短链") }}
            </UiButton>
          </div>
        </div>
      </form>

      <div class="st-card st-table-card overflow-hidden">
        <DataTable
          :columns="columns"
          :rows="items"
          :row-key="(row) => row.id"
          :label="t('短链列表')"
          :loading="loading && items.length === 0"
          :skeleton-rows="4"
          :empty="!loading && items.length === 0"
          fill
          clickable-rows
          row-class="group"
          @row-click="openDetail"
        >
          <template #cell-code="{ row }">
            <div class="min-w-0">
              <div class="flex items-center gap-1.5">
                <code class="mono break-all text-[13px] font-semibold text-ink">/d/{{ row.code }}</code>
              </div>
              <div v-if="row.note" class="mt-1 truncate text-[12px] text-ink-3" :title="row.note">
                {{ row.note }}
              </div>
              <div v-else class="mt-1 text-[12px] text-ink-3">{{ t("未填写备注") }}</div>
            </div>
          </template>
          <template #cell-target="{ row }">
            <div class="mono truncate text-[12px] text-ink" :title="targetDisplayUrlOf(row)">
              {{ targetDisplayUrlOf(row) }}
            </div>
            <div class="mt-1 text-[12px] text-ink-3">
              {{ t("{count} 天有效期", { count: row.ttlDays }) }}
            </div>
          </template>
          <template #cell-status="{ row }">
            <div class="flex items-center gap-2" @click.stop>
              <UiSwitch
                :model-value="row.enabled"
                :disabled="togglingIds.has(row.id)"
                :label="row.enabled ? t('禁用短链') : t('启用短链')"
                @update:model-value="toggleLink(row)"
              />
              <el-tag class="st-pill st-pill--dot" :class="statusClass(row)" :title="statusLabel(row)">{{ statusLabel(row) }}</el-tag>
            </div>
          </template>
          <template #cell-expiry="{ row }">
            <div class="mono text-[12px] text-ink">{{ formatFullTime(row.expiresAt) }}</div>
            <div class="mt-1 text-[11.5px] font-medium" :class="statusTextClass(row)">{{ remainingText(row) }}</div>
          </template>
          <template #cell-access="{ row }">
            <div class="mono text-[13px] font-medium text-ink">{{ t("{count} 次", { count: row.accessCount.toLocaleString() }) }}</div>
            <div class="mt-1 whitespace-nowrap text-[11.5px] text-ink-3">
              {{ row.lastAccessedAt ? formatTime(row.lastAccessedAt) : t("尚未访问") }}
            </div>
          </template>
          <template #cell-createdAt="{ row }">{{ formatFullTime(row.createdAt) }}</template>
          <template #cell-actions="{ row }">
            <div class="st-table-cell-actions">
              <UiButton
                variant="ghost"
                size="sm"
                :title="t('查看详情')"
                :aria-label="t('查看详情')"
                @click.stop="openDetail(row)"
              >
                <Eye class="h-3.5 w-3.5" />
                {{ t("详情") }}
              </UiButton>
              <UiButton
                variant="danger-quiet"
                size="sm"
                :title="t('删除短链')"
                :aria-label="t('删除短链')"
                @click.stop="requestDelete(row)"
              >
                <Trash2 class="h-3.5 w-3.5" />
                {{ t("删除") }}
              </UiButton>
            </div>
          </template>
          <template #mobile="{ row }">
            <MobileCard clickable :aria-label="t('查看短链详情')" @click="openDetail(row)">
              <template #title>
                <el-tag class="st-pill st-pill--dot" :class="statusClass(row)">{{ statusLabel(row) }}</el-tag>
                <code class="st-mcard-primary">/d/{{ row.code }}</code>
              </template>
              <template #aside>
                <ChevronRight class="h-4 w-4 shrink-0" aria-hidden="true" />
              </template>
              <template #subtitle>
                {{ row.note || t("未填写备注") }}
              </template>
              <span class="st-mcard-url" :title="targetDisplayUrlOf(row)">{{ targetDisplayUrlOf(row) }}</span>
              <div class="st-mcard-facts">
                <span class="st-mcard-facts__item">
                  {{ t("到期") }} <span class="mono">{{ formatFullTime(row.expiresAt) }}</span>
                </span>
                <span class="st-mcard-facts__item" :class="statusTextClass(row)">{{ remainingText(row) }}</span>
                <span class="st-mcard-facts__item">
                  {{ t("访问") }} <span class="mono">{{ t("{count} 次", { count: row.accessCount.toLocaleString() }) }}</span>
                </span>
                <span class="st-mcard-facts__item">
                  {{ t("最近") }} <span class="mono">{{ row.lastAccessedAt ? formatTime(row.lastAccessedAt) : t("尚未访问") }}</span>
                </span>
              </div>
              <template #footer>
                <span class="st-mcard-foot-left">
                  <UiSwitch
                    :model-value="row.enabled"
                    :disabled="togglingIds.has(row.id)"
                    :label="row.enabled ? t('禁用短链') : t('启用短链')"
                    @update:model-value="toggleLink(row)"
                  />
                  {{ row.enabled ? t("已启用") : t("已禁用") }}
                </span>
                <div class="st-mcard-actions">
                  <UiButton
                    variant="danger-quiet"
                    size="sm"
                    :title="t('删除短链')"
                    :aria-label="t('删除短链')"
                    @click="requestDelete(row)"
                  >
                    <Trash2 class="h-3.5 w-3.5" />
                    {{ t("删除") }}
                  </UiButton>
                </div>
              </template>
            </MobileCard>
          </template>
          <template #empty>
            <EmptyState :icon="Link2" :title="emptyText" :description="t('可以在公开页生成短链，也可以点击「新建短链」手动创建。')" />
          </template>
        </DataTable>
        <UiPagination
          :total="total"
          :page="page"
          :page-size="pageSize"
          :unit="t('条短链')"
          :disabled="loading"
          @update:page="onPageChange"
          @update:page-size="onPageSizeChange"
        />
      </div>

      <UiDialog
        :open="createOpen"
        size="md"
        :title="t('新建短链')"
        :description="t('短链只指向本站 /sub 转换链接，访问时复用防护、缓存与请求日志。')"
        @update:open="(value) => !value && !creating && (createOpen = false)"
      >
        <form id="shortlink-create-form" class="space-y-4" @submit.prevent="submitCreate">
          <div>
            <label class="st-label st-label--required">{{ t("目标转换链接") }}</label>
            <el-input
              v-model="createForm.targetPath"
              type="textarea"
              :rows="4"
              class="mono"
              placeholder="/sub?target=clash&url=https%3A%2F%2Fexample.com%2Fsub"
            />
            <p class="st-hint">{{ t("可以粘贴 /sub?... 或同域名的完整链接，保存时会自动整理并校验参数。") }}</p>
          </div>
          <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
            <div>
              <label class="st-label">{{ t("自定义短码（可选）") }}</label>
              <el-input v-model="createForm.code" :placeholder="t('例如 my-link')" maxlength="32" />
              <p class="st-hint">{{ t("小写字母、数字和短横线，3-32 位；留空则随机生成 8 位短码。") }}</p>
            </div>
            <div>
              <label class="st-label st-label--required">{{ t("有效期（天）") }}</label>
              <el-input-number
                v-model="createForm.ttlDays"
                :aria-label="t('短链有效期（天）')"
                :min="1"
                :max="3650"
                class="st-el-number mono"
              />
              <p class="st-hint">{{ t("默认值来自「公开服务配置 → 更多设置 → 短链」；后续有效访问会按这个天数顺延。") }}</p>
            </div>
          </div>
          <div>
            <label class="st-label">{{ t("备注（可选）") }}</label>
            <el-input v-model="createForm.note" maxlength="80" :placeholder="t('例如：机场 A 的 Clash 订阅')" />
          </div>
          <p v-if="createError" class="st-field-error" role="alert">{{ createError }}</p>
        </form>
        <template #footer>
          <UiButton variant="quiet" size="sm" :disabled="creating" @click="createOpen = false">{{ t("取消") }}</UiButton>
          <UiButton variant="primary" size="sm" :loading="creating" @click="submitCreate">
            {{ creating ? t("创建中...") : t("创建短链") }}
          </UiButton>
        </template>
      </UiDialog>

      <UiDialog
        :open="detailOpen"
        size="lg"
        :title="selected ? t('短链详情 · /d/{code}', { code: selected.code }) : t('短链详情')"
        :description="selected ? t('创建于 {time}', { time: formatFullTime(selected.createdAt) }) : undefined"
        @update:open="onDetailOpenChange"
        @closed="onDetailClosed"
      >
        <div v-if="selected" class="st-shortlink-detail space-y-6">
          <div class="flex flex-wrap items-center gap-2">
            <el-tag class="st-pill st-pill--dot" :class="statusClass(selected)">{{ statusLabel(selected) }}</el-tag>
            <el-tag class="st-pill">{{ t("有效期 {count} 天", { count: selected.ttlDays }) }}</el-tag>
            <el-tag class="st-pill">{{ t("访问 {count} 次", { count: selected.accessCount.toLocaleString() }) }}</el-tag>
            <el-tag v-if="selected.note" class="st-pill st-shortlink-note-pill">{{ selected.note }}</el-tag>
          </div>

          <section class="space-y-2.5">
            <p class="st-rule-title">{{ t("短链地址") }}</p>
            <div v-if="publicBase" class="flex items-start gap-2 rounded-field border border-line bg-soft px-3 py-2">
              <code class="mono min-w-0 flex-1 break-all text-[12px] leading-relaxed text-ink">{{ shortUrlOf(selected) }}</code>
              <UiButton
                variant="ghost"
                size="sm"
                class="st-copy-compact shrink-0"
                :class="{ 'is-copied': isCopied(shortCopyKey(selected)) }"
                :title="isCopied(shortCopyKey(selected)) ? t('已复制短链地址') : t('复制短链地址')"
                :aria-label="isCopied(shortCopyKey(selected)) ? t('已复制短链地址') : t('复制短链地址')"
                @click="copyShortLink(selected)"
              >
                <Check v-if="isCopied(shortCopyKey(selected))" class="h-3.5 w-3.5" />
                <Copy v-else class="h-3.5 w-3.5" />
                {{ isCopied(shortCopyKey(selected)) ? t("已复制") : t("复制") }}
              </UiButton>
            </div>
            <div v-else class="st-shortlink-setup-row" role="status">
              <div class="min-w-0 flex-1 text-xs leading-relaxed text-ink-2">
                <p class="font-medium text-ink">{{ t("请先配置公开访问地址") }}</p>
                <p class="mt-0.5 text-[11.5px] text-ink-3">
                  {{ t("配置公网域名后即可生成并复制完整短链（当前短码：/d/{code}）。", { code: selected.code }) }}
                </p>
              </div>
              <UiButton
                variant="primary"
                size="sm"
                class="shrink-0"
                @click="detailOpen = false; emit('openPublicSettings', 'base-url')"
              >
                {{ t("去配置") }}
              </UiButton>
            </div>
          </section>

          <section class="space-y-2.5">
            <p class="st-rule-title">{{ t("对应完整转换链接") }}</p>
            <div class="flex items-start gap-2 rounded-field border border-line bg-soft px-3 py-2">
              <code class="mono min-w-0 flex-1 break-all text-[12px] leading-relaxed text-ink">{{ targetDisplayUrlOf(selected) }}</code>
              <UiButton
                v-if="publicBase && !isMaskedUrl(selected.targetPath)"
                variant="ghost"
                size="sm"
                class="st-copy-compact shrink-0"
                :class="{ 'is-copied': isCopied(targetCopyKey(selected)) }"
                :title="isCopied(targetCopyKey(selected)) ? t('已复制转换链接') : t('复制转换链接')"
                :aria-label="isCopied(targetCopyKey(selected)) ? t('已复制转换链接') : t('复制转换链接')"
                @click="copyTargetLink(selected)"
              >
                <Check v-if="isCopied(targetCopyKey(selected))" class="h-3.5 w-3.5" />
                <Copy v-else class="h-3.5 w-3.5" />
                {{ isCopied(targetCopyKey(selected)) ? t("已复制") : t("复制") }}
              </UiButton>
              <UiButton
                v-else-if="isMaskedUrl(selected.targetPath)"
                variant="ghost"
                size="sm"
                class="st-copy-compact shrink-0"
                :title="t('解锁')"
                :aria-label="t('解锁')"
                @click="unlockMaskedUrls"
              >
                <Lock class="h-3.5 w-3.5" />
                {{ t("解锁") }}
              </UiButton>
            </div>
            <p v-if="!publicBase" class="st-hint">
              {{ t("配置公开访问地址后可复制完整链接。") }}
            </p>
            <p class="st-hint">
              {{ t("访问 /d/{code} 会直接走该 /sub 链接的转换、防护、缓存与日志流程；请求日志里会同时记录短码和完整链接。", { code: selected.code }) }}
            </p>
          </section>

          <section class="space-y-2.5">
            <p class="st-rule-title">{{ t("有效期与访问") }}</p>
            <dl class="grid grid-cols-1 gap-3 rounded-card border border-line bg-soft p-4 sm:grid-cols-2">
              <div>
                <dt class="text-[12px] text-ink-3">{{ t("到期时间") }}</dt>
                <dd class="mono mt-1 break-words text-[13px] text-ink">
                  {{ formatFullTime(selected.expiresAt) }}
                  <span class="text-ink-3">{{ t("（{text}）", { text: remainingText(selected) }) }}</span>
                </dd>
              </div>
              <div>
                <dt class="text-[12px] text-ink-3">{{ t("最近访问") }}</dt>
                <dd class="mono mt-1 text-[13px] text-ink">
                  {{ selected.lastAccessedAt ? formatFullTime(selected.lastAccessedAt) : t("尚未访问") }}
                </dd>
              </div>
              <div>
                <dt class="text-[12px] text-ink-3">{{ t("创建时间") }}</dt>
                <dd class="mono mt-1 text-[13px] text-ink">{{ formatFullTime(selected.createdAt) }}</dd>
              </div>
              <div>
                <dt class="text-[12px] text-ink-3">{{ t("最近更新") }}</dt>
                <dd class="mono mt-1 text-[13px] text-ink">{{ formatFullTime(selected.updatedAt) }}</dd>
              </div>
            </dl>
          </section>

          <section class="space-y-3">
            <p class="st-rule-title">{{ t("编辑短链") }}</p>
            <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
              <div>
                <label class="st-label">{{ t("备注") }}</label>
                <el-input v-model="editForm.note" maxlength="80" :placeholder="t('可选备注')" />
              </div>
              <div>
                <label class="st-label">{{ t("有效期（天）") }}</label>
                <el-input-number
                  v-model="editForm.ttlDays"
                  :aria-label="t('短链有效期（天）')"
                  :min="1"
                  :max="3650"
                  class="st-el-number mono"
                />
                <p class="st-hint">{{ t("修改有效期会从当前时间重新计算到期时间。") }}</p>
              </div>
            </div>
            <div class="flex items-start justify-between gap-4 rounded-card border border-line bg-soft p-3.5">
              <div>
                <h4 class="st-settings-block-title">{{ t("启用短链") }}</h4>
                <p class="st-settings-block-desc">{{ t("禁用后 /d/{code} 返回 404，短链记录和统计保留", { code: selected.code }) }}</p>
              </div>
              <UiSwitch v-model="editForm.enabled" :label="t('启用短链')" />
            </div>
            <p v-if="editError" class="st-field-error" role="alert">{{ editError }}</p>
          </section>
        </div>
        <template #footer>
          <UiButton
            variant="danger-quiet"
            size="sm"
            :disabled="!selected || savingEdit || renewing"
            @click="selected && requestDelete(selected)"
          >
            <Trash2 class="h-3.5 w-3.5" /> {{ t("删除") }}
          </UiButton>
          <span class="st-dialog-foot-divider" aria-hidden="true"></span>
          <UiButton variant="quiet" size="sm" :disabled="savingEdit || renewing" @click="closeDetail">{{ t("关闭") }}</UiButton>
          <UiButton variant="quiet" size="sm" :disabled="!selected || renewing || savingEdit" @click="renewSelected">
            <RotateCcw class="h-3.5 w-3.5" :class="{ 'animate-spin': renewing }" />
            {{ t("按 {days} 天续期", { days: selected?.ttlDays ?? 90 }) }}
          </UiButton>
          <UiButton variant="primary" size="sm" :loading="savingEdit" :disabled="renewing" @click="saveEdit">
            {{ t("保存修改") }}
          </UiButton>
        </template>
      </UiDialog>

      <ConfirmDialog
        :open="pendingDelete !== null"
        :title="t('删除短链')"
        :message="pendingDelete ? t('确认删除短链 /d/{code} 吗？删除后该短链立即失效且无法恢复，历史请求日志仍会保留。', { code: pendingDelete.code }) : ''"
        :confirm-label="t('删除短链')"
        :loading="deleting"
        @update:open="(value) => !value && !deleting && (pendingDelete = null)"
        @confirm="confirmDelete"
      />
    </template>
  </div>
</template>

<style scoped>
.st-shortlink-summary {
  overflow: hidden;
}

.st-shortlink-summary-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding: 12px 16px;
  border-bottom: 1px solid var(--st-line);
}

.st-shortlink-summary-head .st-card-title {
  margin: 0;
}

.st-shortlink-notice {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px 12px;
  padding: 10px 16px;
  border-top: 1px solid color-mix(in srgb, var(--st-warn) 35%, var(--st-line));
  background: color-mix(in srgb, var(--st-warn) 8%, var(--st-bg));
  color: var(--st-ink-2);
  font-size: 11.5px;
  line-height: 1.55;
}

.st-shortlink-notice-main {
  display: flex;
  flex: 1 1 260px;
  align-items: flex-start;
  gap: 7px;
  min-width: 0;
  color: var(--st-warn);
}

.st-shortlink-notice-main > svg {
  margin-top: 1px;
}

.st-shortlink-notice > .st-btn {
  flex: none;
  min-height: 34px;
}

.st-shortlink-setup-row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 10px 12px;
  padding: 12px 14px;
  border: 1px solid color-mix(in srgb, var(--st-warn) 35%, var(--st-line));
  border-radius: 10px;
  background: color-mix(in srgb, var(--st-warn) 7%, var(--st-bg));
}

.st-shortlink-summary-grid {
  display: grid;
  grid-template-columns: repeat(4, minmax(0, 1fr)) minmax(210px, 1.4fr);
}

.st-shortlink-summary-item {
  display: flex;
  flex-direction: column;
  gap: 4px;
  min-width: 0;
  padding: 13px 16px;
  border-right: 1px solid var(--st-line);
}

.st-shortlink-summary-item:last-child {
  border-right: 0;
}

.st-shortlink-summary-label {
  color: var(--st-ink-3);
  font-size: 12px;
  line-height: 1.4;
}

.st-shortlink-summary-value {
  display: flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
  color: var(--st-ink);
  font-size: 13.5px;
  font-weight: 600;
  line-height: 1.45;
}

.st-shortlink-summary-item--url .st-shortlink-summary-value {
  display: block;
  overflow: hidden;
  color: var(--st-ink-2);
  font-size: 12.5px;
  font-weight: 500;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.st-status-dot {
  flex: none;
  width: 7px;
  height: 7px;
  border-radius: 50%;
  background: var(--st-ink-3);
}

.st-status-dot.is-on {
  background: var(--st-ok);
}

.st-status-dot.is-off {
  background: var(--st-danger);
}

.st-shortlink-detail {
  color: var(--st-ink);
  font-size: 13px;
  line-height: 1.55;
}

.el-tag.st-pill.st-shortlink-note-pill {
  max-width: 100%;
  height: auto;
  min-height: 22px;
  padding-top: 3px;
  padding-bottom: 3px;
  line-height: 1.35;
  white-space: normal;
  overflow-wrap: anywhere;
}

.el-tag.st-pill.st-shortlink-note-pill :deep(.el-tag__content) {
  display: block;
  min-width: 0;
  line-height: inherit;
  text-align: left;
  white-space: normal;
  overflow-wrap: anywhere;
}

@media (max-width: 1023px) {
  .st-shortlink-summary-grid {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }

  .st-shortlink-summary-item {
    border-right: 0;
    border-bottom: 1px solid var(--st-line);
  }

  .st-shortlink-summary-item:nth-child(odd):not(:last-child) {
    border-right: 1px solid var(--st-line);
  }

  .st-shortlink-summary-item--url {
    grid-column: 1 / -1;
    border-right: 0;
    border-bottom: 0;
  }
}

@media (max-width: 639px) {
  .st-shortlink-toolbar :deep(.el-button.st-btn) {
    height: 40px;
  }

  .st-shortlink-actions :deep(.el-button.st-btn:first-child) {
    flex: 0 0 44px;
    width: 44px;
    padding: 0;
  }

  .st-shortlink-actions :deep(.el-button.st-btn:last-child) {
    flex: 1;
  }

  .st-shortlink-summary-head {
    padding: 11px 12px;
  }

  .st-shortlink-summary-head :deep(.el-button.st-btn) {
    height: 34px;
  }

  .st-shortlink-summary-item {
    padding: 11px 12px;
  }

  .st-shortlink-summary-label {
    font-size: 11.5px;
  }

  .st-shortlink-summary-value {
    font-size: 13px;
  }

  .st-shortlink-summary-item--url .st-shortlink-summary-value {
    font-size: 12px;
  }
}
</style>
