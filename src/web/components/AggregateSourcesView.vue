<script setup lang="ts">
import { t } from "@shared/i18n";
import type { AggProfileView, AggSourceInput, AggSourceView } from "@shared/types";
import {
  Clock,
  Lock,
  Pencil,
  Plus,
  RefreshCw,
  Rss,
  Search,
  Server,
  Trash2,
  Upload,
} from "lucide-vue-next";
import { computed, onBeforeUnmount, onMounted, reactive, ref } from "vue";
import { api } from "../api";
import { isMaskedUrl, STAR_STATUS_EVENT, URL_MASK_EVENT, useStarStatus } from "../composables/useStarStatus";
import { formatBytes, formatFullTime, formatTime } from "../format";
import AggNodesDialog from "./AggNodesDialog.vue";
import ConfirmDialog from "./ui/ConfirmDialog.vue";
import EmptyState from "./ui/EmptyState.vue";
import UiButton from "./ui/UiButton.vue";
import UiDialog from "./ui/UiDialog.vue";
import UiPageLoading from "./ui/UiPageLoading.vue";
import UiSegmented from "./ui/UiSegmented.vue";
import UiSelect from "./ui/UiSelect.vue";
import UiSwitch from "./ui/UiSwitch.vue";

const HIDDEN_URL = "https://hidden.invalid/star-required";
const REFRESH_MIN_MINUTES = 1;
const REFRESH_MAX_MINUTES = 525_600;
const REFRESH_CONCURRENCY = 6;

const editingUrlMasked = ref(false);
const { unlockSubscriptionUrls } = useStarStatus();

function unlockMaskedUrl() {
  void unlockSubscriptionUrls((msg, tone) => emit("notify", msg, tone));
}

const emit = defineEmits<{
  notify: [msg: string, tone?: "ok" | "err"];
}>();

const items = ref<AggSourceView[]>([]);
const profiles = ref<AggProfileView[]>([]);
const loading = ref(true);
const ready = ref(false);

// Concurrent per-source operation sets
const refreshingIds = reactive(new Set<number>());
const togglingIds = reactive(new Set<number>());

// Bounded-concurrency batch refresh progress
const batchRefreshing = ref(false);
const batchProgress = reactive({ done: 0, total: 0, ok: 0, failed: 0 });

// Search / filter / sort
const search = ref("");
const statusFilter = ref("all");
const sortMode = ref("default");

const defaultRefreshMinutes = ref(360);
const defaultDialogOpen = ref(false);
const defaultForm = reactive({ refreshInterval: "" });
const defaultFormError = ref("");
const savingDefault = ref(false);

const formOpen = ref(false);
const editing = ref<AggSourceView | null>(null);
const form = reactive({
  name: "",
  url: "",
  userAgent: "",
  note: "",
  refreshInterval: "",
  enabled: true,
});
const formError = ref("");
const saving = ref(false);

const importOpen = ref(false);
const importForm = reactive({ text: "", userAgent: "" });
const importError = ref("");
const importing = ref(false);

const pendingDelete = ref<AggSourceView | null>(null);
const deleting = ref(false);

const nodesDialog = reactive({
  open: false,
  sourceId: null as number | null,
  title: "",
});

const profileRefCountMap = computed(() => {
  const counts = new Map<number, number>();
  for (const profile of profiles.value) {
    for (const sid of profile.sourceIds) {
      counts.set(sid, (counts.get(sid) ?? 0) + 1);
    }
  }
  return counts;
});

const summary = computed(() => {
  const list = items.value;
  let remainingBytes = 0;
  let hasTraffic = false;
  for (const item of list) {
    if (!item.enabled || item.total == null || item.total <= 0) continue;
    hasTraffic = true;
    const used = (item.upload ?? 0) + (item.download ?? 0);
    remainingBytes += Math.max(0, item.total - used);
  }
  return {
    total: list.length,
    enabled: list.filter((item) => item.enabled).length,
    nodes: list.reduce((sum, item) => sum + (item.enabled ? item.nodeCount : 0), 0),
    remaining: hasTraffic ? formatBytes(remainingBytes) : "—",
    errors: list.filter((item) => item.enabled && item.lastStatus === "error").length,
  };
});

const statusOptions = computed(() => [
  { label: t("全部"), value: "all" },
  { label: t("正常"), value: "ok" },
  { label: t("异常"), value: "error" },
  { label: t("已停用"), value: "disabled" },
]);

const sortOptions = computed(() => [
  { value: "default", label: t("默认顺序") },
  { value: "nodes", label: t("节点最多") },
  { value: "expire", label: t("最近到期") },
  { value: "traffic", label: t("流量占比") },
  { value: "recent", label: t("最近刷新") },
]);

const filteredItems = computed(() => {
  const q = search.value.trim().toLowerCase();
  const list = items.value.filter((item) => {
    if (statusFilter.value === "ok" && (!item.enabled || item.lastStatus !== "ok")) return false;
    if (statusFilter.value === "error" && (!item.enabled || item.lastStatus !== "error")) return false;
    if (statusFilter.value === "disabled" && item.enabled) return false;
    if (!q) return true;
    return (
      item.name.toLowerCase().includes(q) ||
      item.host.toLowerCase().includes(q) ||
      item.note.toLowerCase().includes(q) ||
      item.format.toLowerCase().includes(q)
    );
  });
  const sorted = [...list];
  if (sortMode.value === "nodes") {
    sorted.sort((a, b) => b.nodeCount - a.nodeCount || a.id - b.id);
  } else if (sortMode.value === "expire") {
    sorted.sort((a, b) => {
      const ae = a.expireAt && a.expireAt > 0 ? a.expireAt : Number.MAX_SAFE_INTEGER;
      const be = b.expireAt && b.expireAt > 0 ? b.expireAt : Number.MAX_SAFE_INTEGER;
      return ae - be || a.id - b.id;
    });
  } else if (sortMode.value === "traffic") {
    sorted.sort((a, b) => (trafficPercent(b) ?? -1) - (trafficPercent(a) ?? -1) || a.id - b.id);
  } else if (sortMode.value === "recent") {
    sorted.sort((a, b) => (b.lastFetchAt ?? 0) - (a.lastFetchAt ?? 0) || a.id - b.id);
  }
  return sorted;
});

function formatIntervalDuration(minutes: number): string {
  const safe = Number.isFinite(minutes) && minutes > 0 ? Math.round(minutes) : 360;
  if (safe >= 60 && safe % 60 === 0) {
    return t("{hours} 小时", { hours: safe / 60 });
  }
  return t("{minutes} 分钟", { minutes: safe });
}

const defaultIntervalLabel = computed(() => formatIntervalDuration(defaultRefreshMinutes.value));

function refreshIntervalText(item: AggSourceView): string {
  if (item.refreshIntervalMinutes > 0) {
    return t("每 {interval}（自定义）", {
      interval: formatIntervalDuration(item.refreshIntervalMinutes),
    });
  }
  return t("每 {interval}（默认）", {
    interval: formatIntervalDuration(defaultRefreshMinutes.value),
  });
}

function parseRefreshMinutes(raw: string): { ok: true; minutes: number } | { ok: false; error: string } {
  const trimmed = raw.trim();
  if (trimmed === "") return { ok: true, minutes: 0 };
  if (!/^\d+$/.test(trimmed)) {
    return { ok: false, error: t("刷新间隔需为 1–525600 分钟的整数") };
  }
  const minutes = Number(trimmed);
  if (!Number.isSafeInteger(minutes) || minutes < REFRESH_MIN_MINUTES || minutes > REFRESH_MAX_MINUTES) {
    return { ok: false, error: t("刷新间隔需为 1–525600 分钟的整数") };
  }
  return { ok: true, minutes };
}

function upsertSource(next: AggSourceView) {
  const idx = items.value.findIndex((row) => row.id === next.id);
  if (idx >= 0) {
    items.value = items.value.map((row) => (row.id === next.id ? next : row));
  } else {
    items.value = [...items.value, next];
  }
}

async function load() {
  loading.value = true;
  try {
    const [sourceRes, profileRes] = await Promise.all([
      api.aggSources(),
      api.aggProfiles().catch(() => ({ items: [] as AggProfileView[] })),
    ]);
    items.value = sourceRes.items;
    profiles.value = profileRes.items;
    defaultRefreshMinutes.value = sourceRes.defaultRefreshIntervalMinutes || 360;
    if (formOpen.value && editing.value && editingUrlMasked.value) {
      const refreshed = sourceRes.items.find((row) => row.id === editing.value!.id);
      if (refreshed) {
        editing.value = refreshed;
        const stillMasked = !refreshed.url || isMaskedUrl(refreshed.url) || refreshed.url === HIDDEN_URL;
        if (!stillMasked && form.url.trim() === "") {
          form.url = refreshed.url;
          editingUrlMasked.value = false;
        }
      }
    }
  } catch (err) {
    emit(
      "notify",
      t("加载订阅源失败：{reason}", {
        reason: err instanceof Error ? err.message : t("未知错误"),
      }),
      "err",
    );
  } finally {
    loading.value = false;
    ready.value = true;
  }
}

function openNodes(item: AggSourceView) {
  nodesDialog.sourceId = item.id;
  nodesDialog.title = t("节点列表 · {name}", { name: item.name });
  nodesDialog.open = true;
}

function openCreate() {
  editing.value = null;
  editingUrlMasked.value = false;
  Object.assign(form, { name: "", url: "", userAgent: "", note: "", refreshInterval: "", enabled: true });
  formError.value = "";
  formOpen.value = true;
}

function openEdit(item: AggSourceView) {
  editing.value = item;
  const masked = !item.url || isMaskedUrl(item.url) || item.url === HIDDEN_URL;
  editingUrlMasked.value = masked;
  Object.assign(form, {
    name: item.name,
    url: masked ? "" : item.url,
    userAgent: item.userAgent,
    note: item.note,
    refreshInterval: item.refreshIntervalMinutes > 0 ? String(item.refreshIntervalMinutes) : "",
    enabled: item.enabled,
  });
  formError.value = "";
  formOpen.value = true;
}

function openDefaultSettings() {
  defaultForm.refreshInterval = String(defaultRefreshMinutes.value || 360);
  defaultFormError.value = "";
  defaultDialogOpen.value = true;
}

function closeDefaultSettings() {
  if (savingDefault.value) return;
  defaultDialogOpen.value = false;
}

async function saveDefaultSettings() {
  if (savingDefault.value) return;
  const parsed = parseRefreshMinutes(defaultForm.refreshInterval);
  if (!parsed.ok || parsed.minutes < REFRESH_MIN_MINUTES) {
    defaultFormError.value = parsed.ok ? t("刷新间隔需为 1–525600 分钟的整数") : parsed.error;
    return;
  }
  savingDefault.value = true;
  defaultFormError.value = "";
  try {
    const settings = await api.getSettings();
    const saved = await api.saveSettings({
      ...settings,
      aggDefaultRefreshMinutes: parsed.minutes,
    });
    defaultRefreshMinutes.value = saved.aggDefaultRefreshMinutes || 360;
    defaultDialogOpen.value = false;
    emit(
      "notify",
      t("默认刷新间隔已更新为 {interval}", {
        interval: formatIntervalDuration(defaultRefreshMinutes.value),
      }),
      "ok",
    );
  } catch (err) {
    defaultFormError.value = t("保存默认刷新间隔失败：{reason}", {
      reason: err instanceof Error ? err.message : t("未知错误"),
    });
  } finally {
    savingDefault.value = false;
  }
}

function closeForm() {
  if (saving.value) return;
  formOpen.value = false;
}

async function submitForm() {
  if (saving.value) return;
  const url = form.url.trim();
  const keepMaskedUrl = Boolean(editing.value && editingUrlMasked.value && !url);
  if (!url && !keepMaskedUrl) {
    formError.value = t("请填写订阅链接");
    return;
  }
  const interval = parseRefreshMinutes(form.refreshInterval);
  if (!interval.ok) {
    formError.value = interval.error;
    return;
  }
  const prev = editing.value;
  const shouldTriggerFetch = !prev || (!keepMaskedUrl && url !== prev.url) || form.userAgent.trim() !== prev.userAgent;
  const payload: AggSourceInput = {
    name: form.name.trim() || undefined,
    url: keepMaskedUrl ? undefined : url,
    userAgent: form.userAgent.trim(),
    note: form.note.trim(),
    enabled: form.enabled,
    refreshIntervalMinutes: interval.minutes,
    skipFetch: true,
  };
  saving.value = true;
  formError.value = "";
  try {
    const saved = prev
      ? await api.updateAggSource(prev.id, payload)
      : await api.createAggSource(payload);
    upsertSource(saved);
    formOpen.value = false;
    emit(
      "notify",
      prev
        ? t("订阅源「{name}」已保存", { name: saved.name })
        : t("订阅源「{name}」已添加，正在后台抓取", { name: saved.name }),
      "ok",
    );
    if (shouldTriggerFetch && saved.enabled) {
      void refreshOne(saved, true);
    }
  } catch (err) {
    formError.value = err instanceof Error ? err.message : t("保存订阅源失败");
  } finally {
    saving.value = false;
  }
}

function parseImportLines(raw: string): Array<{ name?: string; url: string }> {
  const out: Array<{ name?: string; url: string }> = [];
  for (const line of raw.split(/\r?\n/)) {
    const trimmed = line.trim();
    if (!trimmed) continue;
    const pipeIdx = trimmed.indexOf("|");
    if (pipeIdx > 0) {
      const name = trimmed.slice(0, pipeIdx).trim();
      const url = trimmed.slice(pipeIdx + 1).trim();
      if (/^https?:\/\//i.test(url)) {
        out.push({ name: name || undefined, url });
        continue;
      }
    }
    const urlMatch = trimmed.match(/https?:\/\/\S+/i);
    if (urlMatch) {
      const url = urlMatch[0];
      const name = trimmed.replace(url, "").trim();
      out.push({ name: name || undefined, url });
    }
  }
  return out;
}

const parsedImportEntries = computed(() => parseImportLines(importForm.text));

function openImport() {
  importForm.text = "";
  importForm.userAgent = "";
  importError.value = "";
  importOpen.value = true;
}

async function runConcurrentPool<T>(
  list: T[],
  limit: number,
  worker: (item: T) => Promise<void>,
) {
  let index = 0;
  const count = Math.min(Math.max(1, limit), list.length);
  const runners = Array.from({ length: count }, async () => {
    while (index < list.length) {
      const current = list[index++]!;
      await worker(current);
    }
  });
  await Promise.all(runners);
}

async function submitImport() {
  if (importing.value) return;
  const entries = parsedImportEntries.value;
  if (entries.length === 0) {
    importError.value = t("未识别到有效的 http/https 订阅链接");
    return;
  }
  importing.value = true;
  importError.value = "";
  const created: AggSourceView[] = [];
  let failed = 0;
  try {
    await runConcurrentPool(entries, REFRESH_CONCURRENCY, async (entry) => {
      try {
        const saved = await api.createAggSource({
          name: entry.name,
          url: entry.url,
          userAgent: importForm.userAgent.trim(),
          enabled: true,
          skipFetch: true,
        });
        created.push(saved);
        upsertSource(saved);
      } catch {
        failed += 1;
      }
    });
    importOpen.value = false;
    emit(
      "notify",
      failed > 0
        ? t("已导入 {created} 个订阅源（{failed} 个失败），正在并发抓取", { created: created.length, failed })
        : t("已导入 {created} 个订阅源，正在并发抓取", { created: created.length }),
      failed > 0 && created.length === 0 ? "err" : "ok",
    );
    if (created.length > 0) {
      void refreshSourcesBatch(created);
    }
  } finally {
    importing.value = false;
  }
}

async function toggleEnabled(item: AggSourceView, nextEnabled: boolean) {
  if (togglingIds.has(item.id)) return;
  togglingIds.add(item.id);
  try {
    const saved = await api.updateAggSource(item.id, { enabled: nextEnabled });
    upsertSource(saved);
    emit(
      "notify",
      nextEnabled
        ? t("已启用「{name}」", { name: saved.name })
        : t("已停用「{name}」", { name: saved.name }),
      "ok",
    );
  } catch (err) {
    emit(
      "notify",
      t("更新状态失败：{reason}", {
        reason: err instanceof Error ? err.message : t("未知错误"),
      }),
      "err",
    );
  } finally {
    togglingIds.delete(item.id);
  }
}

function statusMeta(item: AggSourceView): { label: string; className: string } {
  if (refreshingIds.has(item.id)) return { label: t("刷新中"), className: "st-pill--accent" };
  if (!item.enabled) return { label: t("已停用"), className: "" };
  if (item.lastStatus === "error") return { label: t("抓取失败"), className: "st-pill--danger" };
  if (item.lastStatus === "ok") return { label: t("正常"), className: "st-pill--ok" };
  return { label: t("未刷新"), className: "st-pill--warn" };
}

function trafficText(item: AggSourceView): string {
  if (item.total == null || item.total <= 0) return t("未提供流量信息");
  const used = (item.upload ?? 0) + (item.download ?? 0);
  return `${formatBytes(used)} / ${formatBytes(item.total)}`;
}

function trafficRemaining(item: AggSourceView): string | null {
  if (item.total == null || item.total <= 0) return null;
  const used = (item.upload ?? 0) + (item.download ?? 0);
  return t("剩余 {size}", { size: formatBytes(Math.max(0, item.total - used)) });
}

function trafficPercent(item: AggSourceView): number | null {
  if (item.total == null || item.total <= 0) return null;
  const used = (item.upload ?? 0) + (item.download ?? 0);
  return Math.min(100, Math.round((used / item.total) * 100));
}

function expireBadge(item: AggSourceView): { label: string; className: string; title: string } {
  if (item.expireAt == null || item.expireAt <= 0) {
    return { label: t("到期未知"), className: "", title: "" };
  }
  const ms = item.expireAt * 1000;
  const diff = ms - Date.now();
  const title = formatFullTime(ms);
  if (diff <= 0) return { label: t("已过期"), className: "st-pill--danger", title };
  if (diff < 86_400_000) return { label: t("不足 1 天"), className: "st-pill--warn", title };
  const days = Math.ceil(diff / 86_400_000);
  if (days <= 7) return { label: t("{count} 天后到期", { count: days }), className: "st-pill--warn", title };
  return { label: t("剩余 {count} 天", { count: days }), className: "st-pill--ok", title };
}

async function refreshOne(item: AggSourceView, quiet = false): Promise<boolean> {
  if (refreshingIds.has(item.id)) return false;
  refreshingIds.add(item.id);
  try {
    const res = await api.refreshAggSource(item.id);
    upsertSource(res.source);
    if (!quiet) {
      if (res.ok) {
        emit(
          "notify",
          t("已刷新「{name}」：{count} 个节点", {
            name: res.source.name,
            count: res.source.nodeCount,
          }),
          "ok",
        );
      } else {
        emit(
          "notify",
          t("刷新「{name}」失败：{reason}", {
            name: res.source.name,
            reason: res.error || t("未知错误"),
          }),
          "err",
        );
      }
    }
    return res.ok;
  } catch (err) {
    if (!quiet) {
      emit(
        "notify",
        t("刷新失败：{reason}", {
          reason: err instanceof Error ? err.message : t("未知错误"),
        }),
        "err",
      );
    }
    return false;
  } finally {
    refreshingIds.delete(item.id);
  }
}

async function refreshSourcesBatch(targets: AggSourceView[]) {
  const active = targets.filter((item) => item.enabled && !refreshingIds.has(item.id));
  if (active.length === 0) return;
  batchRefreshing.value = true;
  Object.assign(batchProgress, { done: 0, total: active.length, ok: 0, failed: 0 });
  try {
    await runConcurrentPool(active, REFRESH_CONCURRENCY, async (source) => {
      const ok = await refreshOne(source, true);
      batchProgress.done += 1;
      if (ok) batchProgress.ok += 1;
      else batchProgress.failed += 1;
    });
    emit(
      "notify",
      batchProgress.failed > 0
        ? t("已完成并发刷新：{ok} 成功，{failed} 失败", {
            ok: batchProgress.ok,
            failed: batchProgress.failed,
          })
        : t("已并发刷新 {ok} 个订阅源", { ok: batchProgress.ok }),
      batchProgress.failed > 0 ? "err" : "ok",
    );
  } finally {
    batchRefreshing.value = false;
  }
}

function refreshAll() {
  const targets = items.value.filter((item) => item.enabled);
  if (targets.length === 0) return;
  void refreshSourcesBatch(targets);
}

async function confirmDelete() {
  const target = pendingDelete.value;
  if (!target || deleting.value) return;
  deleting.value = true;
  try {
    await api.deleteAggSource(target.id);
    items.value = items.value.filter((row) => row.id !== target.id);
    pendingDelete.value = null;
    emit("notify", t("已删除订阅源「{name}」", { name: target.name }), "ok");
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

function handleVisibilityRefresh() {
  void load();
}

onMounted(() => {
  window.addEventListener(URL_MASK_EVENT, handleVisibilityRefresh);
  window.addEventListener(STAR_STATUS_EVENT, handleVisibilityRefresh);
  void load();
});

onBeforeUnmount(() => {
  window.removeEventListener(URL_MASK_EVENT, handleVisibilityRefresh);
  window.removeEventListener(STAR_STATUS_EVENT, handleVisibilityRefresh);
});
</script>

<template>
  <div class="st-page">
    <UiPageLoading v-if="!ready" :label="t('正在加载订阅源...')" />
    <template v-else>
      <section class="st-card st-page-intro">
        <div class="st-card-head-main st-page-intro-main">
          <span class="st-head-icon st-head-icon--blue"><Rss class="h-3.5 w-3.5" /></span>
          <div class="min-w-0">
            <h2 class="st-card-title">{{ t("订阅源") }}</h2>
            <p class="st-card-meta">
              {{ t("管理上游订阅并支持并发刷新与节点预览，默认每 {interval} 自动更新。", { interval: defaultIntervalLabel }) }}
            </p>
          </div>
        </div>
        <div class="st-page-intro-actions">
          <UiButton variant="quiet" size="sm" @click="openDefaultSettings">
            <Clock class="h-3.5 w-3.5" />
            {{ t("默认间隔") }}
          </UiButton>
          <UiButton variant="quiet" size="sm" @click="openImport">
            <Upload class="h-3.5 w-3.5" />
            {{ t("批量导入") }}
          </UiButton>
          <UiButton
            :disabled="batchRefreshing || summary.enabled === 0"
            variant="quiet"
            size="sm"
            @click="refreshAll"
          >
            <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': batchRefreshing }" />
            {{
              batchRefreshing
                ? t("刷新 {done}/{total}", { done: batchProgress.done, total: batchProgress.total })
                : t("刷新全部")
            }}
          </UiButton>
          <UiButton variant="primary" size="sm" @click="openCreate">
            <Plus class="h-3.5 w-3.5" />
            {{ t("添加订阅源") }}
          </UiButton>
        </div>
      </section>

      <section class="st-card st-stats-card" :aria-label="t('订阅源统计')">
        <div class="st-stats-grid">
          <div class="st-stat-cell">
            <p class="st-stat-label">{{ t("订阅源") }}</p>
            <p class="st-stat-value">
              {{ summary.enabled }} <span class="st-stat-value__unit">/ {{ summary.total }}</span>
            </p>
            <p class="st-stat-meta">{{ t("已启用 / 总计") }}</p>
          </div>
          <div class="st-stat-cell">
            <p class="st-stat-label">{{ t("解析节点") }}</p>
            <p class="st-stat-value">{{ summary.nodes }}</p>
            <p class="st-stat-meta">{{ t("已启用源合计") }}</p>
          </div>
          <div class="st-stat-cell">
            <p class="st-stat-label">{{ t("剩余流量") }}</p>
            <p class="st-stat-value st-stat-value--compact">{{ summary.remaining }}</p>
            <p class="st-stat-meta">{{ t("已统计启用源") }}</p>
          </div>
          <div class="st-stat-cell">
            <p class="st-stat-label">{{ t("抓取异常") }}</p>
            <p class="st-stat-value" :class="summary.errors > 0 ? 'text-danger' : ''">{{ summary.errors }}</p>
            <p class="st-stat-meta">{{ batchRefreshing ? t("并发刷新中") : t("可并发重试") }}</p>
          </div>
        </div>
      </section>

      <section v-if="items.length > 0" class="st-card st-toolbar-card">
        <div class="flex flex-wrap items-center gap-2.5">
          <div class="min-w-[200px] flex-1">
            <el-input
              v-model="search"
              clearable
              :placeholder="t('搜索名称、域名、格式或备注')"
              :aria-label="t('搜索订阅源')"
            >
              <template #prefix>
                <Search class="h-3.5 w-3.5 text-ink-3" />
              </template>
            </el-input>
          </div>
          <div class="st-seg-scroll">
            <UiSegmented v-model="statusFilter" :options="statusOptions" />
          </div>
          <div class="w-full sm:w-[150px]">
            <UiSelect v-model="sortMode" :options="sortOptions" :aria-label="t('排序方式')" />
          </div>
        </div>
      </section>

      <UiPageLoading v-if="loading && items.length === 0" :label="t('正在读取订阅源...')" />
      <div v-else-if="items.length === 0" class="st-card">
        <EmptyState
          :icon="Rss"
          :title="t('还没有订阅源')"
          :description="t('添加或批量导入上游订阅链接，即可查看节点并在聚合分组中组合。')"
        >
          <template #action>
            <div class="flex flex-wrap items-center justify-center gap-2">
              <UiButton variant="quiet" size="sm" @click="openImport">
                <Upload class="h-3.5 w-3.5" />
                {{ t("批量导入") }}
              </UiButton>
              <UiButton variant="primary" size="sm" @click="openCreate">
                <Plus class="h-3.5 w-3.5" />
                {{ t("添加订阅源") }}
              </UiButton>
            </div>
          </template>
        </EmptyState>
      </div>
      <div v-else-if="filteredItems.length === 0" class="st-card">
        <EmptyState
          :icon="Search"
          :title="t('没有匹配的订阅源')"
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
          v-for="item in filteredItems"
          :key="item.id"
          class="st-card flex flex-col p-4"
          :class="{ 'opacity-75': !item.enabled }"
        >
          <div class="flex items-start justify-between gap-3">
            <div class="flex min-w-0 items-start gap-2.5">
              <span
                class="st-head-icon mt-0.5"
                :class="item.lastStatus === 'error' && item.enabled ? 'st-head-icon--rose' : item.enabled ? 'st-head-icon--blue' : 'st-head-icon--amber'"
              >
                <Rss class="h-3.5 w-3.5" />
              </span>
              <div class="min-w-0">
                <h3 class="break-words font-display text-[0.98rem] font-semibold text-ink">{{ item.name }}</h3>
                <p class="mono mt-0.5 truncate text-[11px] text-ink-3" :title="item.host">{{ item.host || t("未知域名") }}</p>
              </div>
            </div>
            <div class="flex shrink-0 items-center gap-2">
              <el-tag class="st-pill st-pill--dot" :class="statusMeta(item).className">
                {{ statusMeta(item).label }}
              </el-tag>
              <UiSwitch
                :model-value="item.enabled"
                :disabled="togglingIds.has(item.id)"
                :label="item.enabled ? t('停用订阅源') : t('启用订阅源')"
                @update:model-value="(val) => toggleEnabled(item, Boolean(val))"
              />
            </div>
          </div>

          <p v-if="item.note" class="mt-2 line-clamp-2 text-[11.5px] leading-relaxed text-ink-2">{{ item.note }}</p>

          <dl class="mt-3 grid grid-cols-3 gap-2 rounded-field border border-line bg-soft px-3 py-2.5 text-[11px]">
            <button
              type="button"
              class="min-w-0 text-left transition-opacity hover:opacity-80"
              :title="t('点击查看节点')"
              @click="openNodes(item)"
            >
              <dt class="text-ink-3">{{ t("节点数") }}</dt>
              <dd class="mono mt-0.5 truncate font-semibold text-brand-text">{{ item.nodeCount }}</dd>
            </button>
            <div class="min-w-0">
              <dt class="text-ink-3">{{ t("格式") }}</dt>
              <dd class="mono mt-0.5 truncate uppercase text-ink-2" :title="item.format">{{ item.format || "—" }}</dd>
            </div>
            <div class="min-w-0">
              <dt class="text-ink-3">{{ t("最近刷新") }}</dt>
              <dd class="mt-0.5 truncate text-ink-2" :title="item.lastFetchAt ? formatFullTime(item.lastFetchAt) : ''">
                {{ item.lastFetchAt ? formatTime(item.lastFetchAt) : t("未刷新") }}
              </dd>
            </div>
          </dl>

          <div class="mt-2.5 space-y-1.5 text-[11.5px] text-ink-2">
            <div class="flex flex-wrap items-center justify-between gap-2">
              <span class="truncate">{{ trafficText(item) }}</span>
              <span v-if="trafficRemaining(item)" class="mono text-[11px] text-ink-3">
                {{ trafficRemaining(item) }} · {{ trafficPercent(item) }}%
              </span>
            </div>
            <div v-if="trafficPercent(item) !== null" class="h-1.5 overflow-hidden rounded-full bg-line">
              <div
                class="h-full rounded-full transition-all duration-300"
                :class="trafficPercent(item)! >= 90 ? 'bg-danger' : trafficPercent(item)! >= 70 ? 'bg-warn' : 'bg-brand'"
                :style="{ width: trafficPercent(item) + '%' }"
              />
            </div>
            <div class="flex flex-wrap items-center gap-1.5 pt-0.5 text-[11px] text-ink-3">
              <el-tag
                class="st-pill st-pill--compact"
                :class="expireBadge(item).className"
                :title="expireBadge(item).title"
              >
                {{ expireBadge(item).label }}
              </el-tag>
              <el-tag class="st-pill st-pill--compact">{{ refreshIntervalText(item) }}</el-tag>
              <el-tag v-if="profileRefCountMap.get(item.id)" class="st-pill st-pill--compact st-pill--accent">
                {{ t("引用 {count}", { count: profileRefCountMap.get(item.id) ?? 0 }) }}
              </el-tag>
            </div>
          </div>

          <p
            v-if="item.lastError"
            class="mt-2.5 line-clamp-2 rounded-field bg-danger-soft px-2.5 py-1.5 text-[11px] leading-relaxed break-all text-danger"
            :title="item.lastError"
          >
            {{ item.lastError }}
          </p>

          <div class="mt-auto flex flex-wrap items-center gap-1.5 pt-3">
            <UiButton variant="quiet" size="sm" @click="openNodes(item)">
              <Server class="h-3 w-3" />
              {{ t("查看节点") }}
            </UiButton>
            <UiButton
              variant="quiet"
              size="sm"
              :disabled="refreshingIds.has(item.id)"
              @click="refreshOne(item)"
            >
              <RefreshCw class="h-3 w-3" :class="{ 'animate-spin': refreshingIds.has(item.id) }" />
              {{ refreshingIds.has(item.id) ? t("刷新中") : t("刷新") }}
            </UiButton>
            <UiButton variant="ghost" size="sm" @click="openEdit(item)">
              <Pencil class="h-3 w-3" />
              {{ t("编辑") }}
            </UiButton>
            <UiButton variant="ghost" size="sm" class="ml-auto text-danger hover:text-danger" @click="pendingDelete = item">
              <Trash2 class="h-3 w-3" />
              {{ t("删除") }}
            </UiButton>
          </div>
        </article>
      </div>
    </template>

    <AggNodesDialog
      :open="nodesDialog.open"
      mode="source"
      :target-id="nodesDialog.sourceId"
      :title="nodesDialog.title"
      @update:open="(val) => (nodesDialog.open = val)"
      @notify="(msg, tone) => emit('notify', msg, tone)"
    />

    <UiDialog
      :open="formOpen"
      :title="editing ? t('编辑订阅源') : t('添加订阅源')"
      :description="t('支持 Clash YAML、Sing-box、Base64 节点列表；保存后在后台并发抓取')"
      size="md"
      @update:open="(value) => !value && closeForm()"
    >
      <form id="agg-source-form" class="space-y-4" @submit.prevent="submitForm">
        <el-alert v-if="formError" :title="formError" type="error" :closable="false" show-icon class="st-el-alert" />
        <div>
          <label class="st-label">{{ t("订阅源名称") }}</label>
          <el-input v-model="form.name" maxlength="60" :placeholder="t('留空自动使用域名')" />
        </div>
        <div>
          <div class="mb-1 flex items-center justify-between gap-2">
            <label class="st-label !mb-0" :class="{ 'st-label--required': !editingUrlMasked }">{{ t("订阅链接") }}</label>
            <UiButton
              v-if="editingUrlMasked"
              variant="ghost"
              size="sm"
              class="h-6 px-2 text-[0.72rem]"
              :title="t('解锁')"
              :aria-label="t('解锁')"
              @click="unlockMaskedUrl"
            >
              <Lock class="h-3 w-3" />
              {{ t("解锁") }}
            </UiButton>
          </div>
          <el-input
            v-model="form.url"
            class="mono"
            :placeholder="editingUrlMasked ? t('当前已脱敏，留空则保留原链接') : 'https://sub.example.com/api/v1/client/subscribe?token=...'"
            spellcheck="false"
            autocomplete="off"
          />
          <p class="st-hint">
            {{
              editingUrlMasked
                ? t("留空保留原订阅地址；输入新链接保存后会自动抓取。")
                : t("支持 http/https；保存后不阻塞弹窗，在列表后台抓取。")
            }}
          </p>
        </div>
        <div>
          <label class="st-label">{{ t("User-Agent（可选）") }}</label>
          <el-input v-model="form.userAgent" maxlength="256" :placeholder="t('留空使用 clash-verge/v2.6.0')" spellcheck="false" />
        </div>
        <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
          <div>
            <label class="st-label">{{ t("刷新间隔（分钟）") }}</label>
            <el-input
              v-model="form.refreshInterval"
              inputmode="numeric"
              autocomplete="off"
              spellcheck="false"
              class="mono"
              :placeholder="t('跟随默认：{interval}', { interval: defaultIntervalLabel })"
            />
          </div>
          <div>
            <label class="st-label">{{ t("备注") }}</label>
            <el-input v-model="form.note" maxlength="120" :placeholder="t('价格、官网等（可选）')" />
          </div>
        </div>
        <div class="flex items-center justify-between gap-4 rounded-field border border-line bg-soft px-3 py-2.5">
          <div>
            <p class="text-xs font-medium text-ink">{{ t("启用订阅源") }}</p>
            <p class="st-hint !mb-0 !mt-0.5">{{ t("停用后不参与自动刷新与聚合输出。") }}</p>
          </div>
          <UiSwitch v-model="form.enabled" :label="t('启用订阅源')" />
        </div>
      </form>
      <template #footer>
        <UiButton variant="quiet" size="sm" :disabled="saving" @click="closeForm">{{ t("取消") }}</UiButton>
        <UiButton type="submit" form="agg-source-form" variant="primary" size="sm" :loading="saving">
          {{ saving ? t("保存中...") : editing ? t("保存") : t("添加") }}
        </UiButton>
      </template>
    </UiDialog>

    <UiDialog
      :open="importOpen"
      :title="t('批量导入订阅源')"
      :description="t('每行一条链接，支持「名称 | 链接」或「名称 链接」格式')"
      size="md"
      @update:open="(value) => !value && !importing && (importOpen = false)"
    >
      <form id="agg-import-form" class="space-y-4" @submit.prevent="submitImport">
        <el-alert v-if="importError" :title="importError" type="error" :closable="false" show-icon class="st-el-alert" />
        <div>
          <label class="st-label st-label--required">{{ t("订阅列表") }}</label>
          <el-input
            v-model="importForm.text"
            type="textarea"
            :rows="6"
            class="mono"
            :placeholder="t('机场A | https://a.example.com/sub\nhttps://b.example.com/sub')"
            spellcheck="false"
          />
          <p class="st-hint">
            {{ t("已识别 {count} 条有效订阅链接；导入后自动并发抓取。", { count: parsedImportEntries.length }) }}
          </p>
        </div>
        <div>
          <label class="st-label">{{ t("统一 User-Agent（可选）") }}</label>
          <el-input v-model="importForm.userAgent" maxlength="256" :placeholder="t('留空使用 clash-verge/v2.6.0')" spellcheck="false" />
        </div>
      </form>
      <template #footer>
        <UiButton variant="quiet" size="sm" :disabled="importing" @click="importOpen = false">{{ t("取消") }}</UiButton>
        <UiButton
          type="submit"
          form="agg-import-form"
          variant="primary"
          size="sm"
          :disabled="parsedImportEntries.length === 0"
          :loading="importing"
        >
          {{ importing ? t("导入中...") : t("导入 {count} 个", { count: parsedImportEntries.length }) }}
        </UiButton>
      </template>
    </UiDialog>

    <UiDialog
      :open="defaultDialogOpen"
      :title="t('默认刷新间隔')"
      :description="t('用于未单独设置间隔的订阅源，保存后立即生效')"
      size="md"
      @update:open="(value) => !value && closeDefaultSettings()"
    >
      <form id="agg-default-refresh-form" class="space-y-4" @submit.prevent="saveDefaultSettings">
        <el-alert v-if="defaultFormError" :title="defaultFormError" type="error" :closable="false" show-icon class="st-el-alert" />
        <div>
          <label class="st-label st-label--required">{{ t("默认刷新间隔（分钟）") }}</label>
          <el-input
            v-model="defaultForm.refreshInterval"
            inputmode="numeric"
            autocomplete="off"
            spellcheck="false"
            class="mono"
            :placeholder="t('例如 360')"
          />
          <p class="st-hint">{{ t("最小 1 分钟，当前为 {interval}。", { interval: defaultIntervalLabel }) }}</p>
        </div>
      </form>
      <template #footer>
        <UiButton variant="quiet" size="sm" :disabled="savingDefault" @click="closeDefaultSettings">{{ t("取消") }}</UiButton>
        <UiButton type="submit" form="agg-default-refresh-form" variant="primary" size="sm" :loading="savingDefault">
          {{ savingDefault ? t("保存中...") : t("保存") }}
        </UiButton>
      </template>
    </UiDialog>

    <ConfirmDialog
      :open="pendingDelete !== null"
      :title="t('删除订阅源')"
      :message="pendingDelete ? t('确认删除订阅源「{name}」吗？聚合分组中的引用会一并移除。', { name: pendingDelete.name }) : ''"
      :confirm-label="t('删除订阅源')"
      :loading="deleting"
      @update:open="(value) => !value && (pendingDelete = null)"
      @confirm="confirmDelete"
    />
  </div>
</template>
