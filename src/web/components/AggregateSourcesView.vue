<script setup lang="ts">
import { t } from "@shared/i18n";
import type { AggSourceInput, AggSourceView } from "@shared/types";
import {
  Clock,
  Lock,
  Pencil,
  Plus,
  RefreshCw,
  Rss,
  Trash2,
} from "lucide-vue-next";
import { computed, onBeforeUnmount, onMounted, reactive, ref } from "vue";
import { api } from "../api";
import { isMaskedUrl, STAR_STATUS_EVENT, URL_MASK_EVENT, useStarStatus } from "../composables/useStarStatus";
import { formatBytes, formatFullTime, formatTime } from "../format";
import ConfirmDialog from "./ui/ConfirmDialog.vue";
import EmptyState from "./ui/EmptyState.vue";
import UiButton from "./ui/UiButton.vue";
import UiDialog from "./ui/UiDialog.vue";
import UiPageLoading from "./ui/UiPageLoading.vue";
import UiSwitch from "./ui/UiSwitch.vue";

const HIDDEN_URL = "https://hidden.invalid/star-required";
const editingUrlMasked = ref(false);
const { unlockSubscriptionUrls } = useStarStatus();

function unlockMaskedUrl() {
  void unlockSubscriptionUrls((msg, tone) => emit("notify", msg, tone));
}

const emit = defineEmits<{
  notify: [msg: string, tone?: "ok" | "err"];
}>();

const items = ref<AggSourceView[]>([]);
const loading = ref(true);
const ready = ref(false);
const refreshingId = ref<number | null>(null);
const refreshingAll = ref(false);

const REFRESH_MIN_MINUTES = 1;
const REFRESH_MAX_MINUTES = 525_600;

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
const pendingDelete = ref<AggSourceView | null>(null);
const deleting = ref(false);

const summary = computed(() => {
  const list = items.value;
  return {
    total: list.length,
    enabled: list.filter((item) => item.enabled).length,
    nodes: list.reduce((sum, item) => sum + (item.enabled ? item.nodeCount : 0), 0),
    errors: list.filter((item) => item.lastStatus === "error").length,
  };
});

function formatIntervalDuration(minutes: number): string {
  const safe = Number.isFinite(minutes) && minutes > 0 ? Math.round(minutes) : 360;
  if (safe >= 60 && safe % 60 === 0) {
    return t("{hours} 小时（{minutes} 分钟）", { hours: safe / 60, minutes: safe });
  }
  return t("{minutes} 分钟", { minutes: safe });
}

const defaultIntervalLabel = computed(() => formatIntervalDuration(defaultRefreshMinutes.value));

function refreshIntervalText(item: AggSourceView): string {
  if (item.refreshIntervalMinutes > 0) {
    return t("刷新间隔：{interval} · 自定义", {
      interval: formatIntervalDuration(item.refreshIntervalMinutes),
    });
  }
  return t("刷新间隔：{interval} · 跟随默认", {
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

async function load() {
  loading.value = true;
  try {
    const res = await api.aggSources();
    items.value = res.items;
    defaultRefreshMinutes.value = res.defaultRefreshIntervalMinutes || 360;
    if (formOpen.value && editing.value && editingUrlMasked.value) {
      const refreshed = res.items.find((row) => row.id === editing.value!.id);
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
  const payload: AggSourceInput = {
    name: form.name.trim() || undefined,
    url: keepMaskedUrl ? undefined : url,
    userAgent: form.userAgent.trim(),
    note: form.note.trim(),
    enabled: form.enabled,
    refreshIntervalMinutes: interval.minutes,
  };
  saving.value = true;
  formError.value = "";
  try {
    const saved = editing.value
      ? await api.updateAggSource(editing.value.id, payload)
      : await api.createAggSource(payload);
    formOpen.value = false;
    if (saved.lastStatus === "error") {
      emit(
        "notify",
        t("订阅源「{name}」已保存，但抓取失败：{reason}", {
          name: saved.name,
          reason: saved.lastError || t("未知错误"),
        }),
        "err",
      );
    } else {
      emit(
        "notify",
        editing.value
          ? t("订阅源「{name}」已更新", { name: saved.name })
          : t("订阅源「{name}」已添加", { name: saved.name }),
        "ok",
      );
    }
    await load();
  } catch (err) {
    formError.value = err instanceof Error ? err.message : t("保存订阅源失败");
  } finally {
    saving.value = false;
  }
}

function statusMeta(item: AggSourceView): { label: string; className: string } {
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

function trafficPercent(item: AggSourceView): number | null {
  if (item.total == null || item.total <= 0) return null;
  const used = (item.upload ?? 0) + (item.download ?? 0);
  return Math.min(100, Math.round((used / item.total) * 100));
}

function expireText(item: AggSourceView): string {
  if (item.expireAt == null || item.expireAt <= 0) return t("未提供到期时间");
  return t("到期 {time}", { time: formatFullTime(item.expireAt * 1000) });
}

async function refreshOne(item: AggSourceView) {
  if (refreshingId.value !== null || refreshingAll.value) return;
  refreshingId.value = item.id;
  try {
    const res = await api.refreshAggSource(item.id);
    items.value = items.value.map((row) => (row.id === res.source.id ? res.source : row));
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
  } catch (err) {
    emit(
      "notify",
      t("刷新失败：{reason}", {
        reason: err instanceof Error ? err.message : t("未知错误"),
      }),
      "err",
    );
  } finally {
    refreshingId.value = null;
  }
}

async function refreshAll() {
  if (refreshingAll.value) return;
  refreshingAll.value = true;
  try {
    const res = await api.refreshAllAggSources();
    items.value = res.items;
    emit(
      "notify",
      res.failed > 0
        ? t("已刷新 {refreshed} 个订阅源，{failed} 个失败", {
            refreshed: res.refreshed,
            failed: res.failed,
          })
        : t("已刷新全部订阅源（{count} 个）", { count: res.refreshed }),
      res.failed > 0 ? "err" : "ok",
    );
  } catch (err) {
    emit(
      "notify",
      t("刷新全部失败：{reason}", {
        reason: err instanceof Error ? err.message : t("未知错误"),
      }),
      "err",
    );
  } finally {
    refreshingAll.value = false;
  }
}

async function confirmDelete() {
  const target = pendingDelete.value;
  if (!target || deleting.value) return;
  deleting.value = true;
  try {
    await api.deleteAggSource(target.id);
    pendingDelete.value = null;
    emit("notify", t("已删除订阅源「{name}」", { name: target.name }), "ok");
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
              {{ t("添加机场订阅链接，后台会按设置的 User-Agent 抓取并解析节点，供聚合分组组合与转发。默认刷新间隔 {interval}，可为单个订阅源单独设置，也可手动刷新。", { interval: defaultIntervalLabel }) }}
            </p>
          </div>
        </div>
        <div class="st-page-intro-actions">
          <UiButton variant="quiet" size="sm" @click="openDefaultSettings">
            <Clock class="h-3.5 w-3.5" />
            {{ t("默认刷新间隔") }}
          </UiButton>
          <UiButton :disabled="refreshingAll || items.length === 0" variant="quiet" size="sm" @click="refreshAll">
            <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': refreshingAll }" />
            {{ refreshingAll ? t("刷新中...") : t("刷新全部") }}
          </UiButton>
          <UiButton variant="primary" size="sm" @click="openCreate">
            <Plus class="h-3.5 w-3.5" />
            {{ t("添加订阅源") }}
          </UiButton>
        </div>
      </section>

      <section class="st-card st-stats-card" :aria-label="t('订阅源')">
        <div class="st-stats-grid">
          <div class="st-stat-cell">
            <p class="st-stat-label">{{ t("订阅源") }}</p>
            <p class="st-stat-value">{{ summary.total }}</p>
          </div>
          <div class="st-stat-cell">
            <p class="st-stat-label">{{ t("已启用") }}</p>
            <p class="st-stat-value">{{ summary.enabled }}</p>
          </div>
          <div class="st-stat-cell">
            <p class="st-stat-label">{{ t("解析节点") }}</p>
            <p class="st-stat-value">{{ summary.nodes }}</p>
          </div>
          <div class="st-stat-cell">
            <p class="st-stat-label">{{ t("抓取异常") }}</p>
            <p class="st-stat-value" :class="summary.errors > 0 ? 'text-danger' : ''">{{ summary.errors }}</p>
          </div>
        </div>
      </section>

      <UiPageLoading v-if="loading && items.length === 0" :label="t('正在读取订阅源...')" />
      <div v-else-if="items.length === 0" class="st-card">
        <EmptyState
          :icon="Rss"
          :title="t('还没有订阅源')"
          :description="t('添加机场订阅链接后，可在「聚合分组」里组合并生成私有订阅链接。')"
        >
          <template #action>
            <UiButton variant="primary" size="sm" @click="openCreate">
              <Plus class="h-3.5 w-3.5" />
              {{ t("添加订阅源") }}
            </UiButton>
          </template>
        </EmptyState>
      </div>

      <div v-else class="st-auto-grid">
        <article
          v-for="item in items"
          :key="item.id"
          class="st-card flex flex-col p-4"
          :class="{ 'opacity-75': !item.enabled }"
        >
          <div class="flex items-start justify-between gap-3">
            <div class="flex min-w-0 items-start gap-2.5">
              <span
                class="st-head-icon mt-0.5"
                :class="item.lastStatus === 'error' ? 'st-head-icon--rose' : item.enabled ? 'st-head-icon--blue' : 'st-head-icon--amber'"
              >
                <Rss class="h-3.5 w-3.5" />
              </span>
              <div class="min-w-0">
                <h3 class="break-words font-display text-[0.98rem] font-semibold text-ink">{{ item.name }}</h3>
                <p class="mono mt-0.5 truncate text-[11px] text-ink-3" :title="item.host">{{ item.host || t("未知域名") }}</p>
              </div>
            </div>
            <el-tag class="st-pill st-pill--dot shrink-0" :class="statusMeta(item).className">
              {{ statusMeta(item).label }}
            </el-tag>
          </div>

          <p v-if="item.note" class="mt-2 line-clamp-2 text-[11.5px] leading-relaxed text-ink-2">{{ item.note }}</p>

          <dl class="mt-3 grid grid-cols-3 gap-2 rounded-field border border-line bg-soft px-3 py-2.5 text-[11px]">
            <div class="min-w-0">
              <dt class="text-ink-3">{{ t("节点数") }}</dt>
              <dd class="mono mt-0.5 truncate font-semibold text-ink">{{ item.nodeCount }}</dd>
            </div>
            <div class="min-w-0">
              <dt class="text-ink-3">{{ t("格式") }}</dt>
              <dd class="mono mt-0.5 truncate text-ink-2" :title="item.format">{{ item.format || "—" }}</dd>
            </div>
            <div class="min-w-0">
              <dt class="text-ink-3">{{ t("最近刷新") }}</dt>
              <dd class="mt-0.5 truncate text-ink-2" :title="item.lastFetchAt ? formatFullTime(item.lastFetchAt) : ''">
                {{ item.lastFetchAt ? formatTime(item.lastFetchAt) : t("尚未刷新") }}
              </dd>
            </div>
          </dl>

          <div class="mt-2.5 space-y-1.5 text-[11.5px] text-ink-2">
            <p class="flex flex-wrap items-center justify-between gap-2">
              <span>{{ trafficText(item) }}</span>
              <span v-if="trafficPercent(item) !== null" class="mono text-[11px] text-ink-3">
                {{ trafficPercent(item) }}%
              </span>
            </p>
            <div v-if="trafficPercent(item) !== null" class="h-1.5 overflow-hidden rounded-full bg-line">
              <div
                class="h-full rounded-full"
                :class="trafficPercent(item)! >= 90 ? 'bg-danger' : trafficPercent(item)! >= 70 ? 'bg-warn' : 'bg-brand'"
                :style="{ width: trafficPercent(item) + '%' }"
              />
            </div>
            <p class="text-[11px] text-ink-3">{{ expireText(item) }}</p>
            <p class="text-[11px] text-ink-3">{{ refreshIntervalText(item) }}</p>
          </div>

          <p v-if="item.lastError" class="mt-2.5 line-clamp-2 rounded-field bg-danger-soft px-2.5 py-1.5 text-[11px] leading-relaxed break-all text-danger" :title="item.lastError">
            {{ item.lastError }}
          </p>

          <div class="mt-auto flex flex-wrap items-center gap-1.5 pt-3">
            <UiButton
              variant="quiet"
              size="sm"
              :disabled="refreshingId === item.id || refreshingAll"
              @click="refreshOne(item)"
            >
              <RefreshCw class="h-3 w-3" :class="{ 'animate-spin': refreshingId === item.id }" />
              {{ refreshingId === item.id ? t("刷新中...") : t("刷新") }}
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

    <UiDialog
      :open="formOpen"
      :title="editing ? t('编辑订阅源') : t('添加订阅源')"
      :description="t('支持 Clash YAML、Sing-box、Base64 节点列表等常见订阅格式')"
      size="md"
      @update:open="(value) => !value && closeForm()"
    >
      <form id="agg-source-form" class="space-y-4" @submit.prevent="submitForm">
        <el-alert v-if="formError" :title="formError" type="error" :closable="false" show-icon class="st-el-alert" />
        <div>
          <label class="st-label">{{ t("订阅源名称") }}</label>
          <el-input v-model="form.name" maxlength="60" :placeholder="t('例如 机场 A（留空则使用域名）')" />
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
            :placeholder="editingUrlMasked ? t('当前已脱敏，留空则保留原订阅链接') : 'https://sub.example.com/api/v1/client/subscribe?token=...'"
            spellcheck="false"
            autocomplete="off"
          />
          <p class="st-hint">
            {{
              editingUrlMasked
                ? t("当前处于脱敏状态，留空保存将保留原订阅地址；如需替换，请输入新的 http/https 链接。")
                : t("仅支持 http/https。添加或修改地址后会自动抓取一次节点与流量信息。")
            }}
          </p>
        </div>
        <div>
          <label class="st-label">{{ t("User-Agent（可选）") }}</label>
          <el-input v-model="form.userAgent" maxlength="256" :placeholder="t('留空使用 clash-verge/v2.6.0')" spellcheck="false" />
          <p class="st-hint">{{ t("部分机场按 User-Agent 返回不同格式或限制订阅，可按需填写。") }}</p>
        </div>
        <div>
          <label class="st-label">{{ t("备注") }}</label>
          <el-input v-model="form.note" maxlength="120" :placeholder="t('价格、到期提醒、官网等（可选）')" />
        </div>
        <div>
          <label class="st-label">{{ t("刷新间隔（分钟）") }}</label>
          <el-input
            v-model="form.refreshInterval"
            inputmode="numeric"
            autocomplete="off"
            spellcheck="false"
            class="mono"
            :placeholder="t('留空跟随默认：{interval}', { interval: defaultIntervalLabel })"
          />
          <p class="st-hint">{{ t("最小 1 分钟，按整数分钟填写；留空跟随默认：{interval}。", { interval: defaultIntervalLabel }) }}</p>
        </div>
        <div class="flex items-center justify-between gap-4 rounded-field border border-line bg-soft px-3 py-2.5">
          <div>
            <p class="text-xs font-medium text-ink">{{ t("启用订阅源") }}</p>
            <p class="st-hint !mb-0 !mt-0.5">{{ t("停用后不会自动刷新，也不会被聚合分组输出。") }}</p>
          </div>
          <UiSwitch v-model="form.enabled" :label="t('启用订阅源')" />
        </div>
      </form>
      <template #footer>
        <UiButton variant="quiet" size="sm" :disabled="saving" @click="closeForm">{{ t("取消") }}</UiButton>
        <UiButton type="submit" form="agg-source-form" variant="primary" size="sm" :loading="saving">
          <template v-if="!saving">{{ editing ? t("保存并刷新") : t("添加并抓取") }}</template>
          <template v-else>{{ editing ? t("保存中...") : t("抓取中...") }}</template>
        </UiButton>
      </template>
    </UiDialog>

    <UiDialog
      :open="defaultDialogOpen"
      :title="t('默认刷新间隔')"
      :description="t('用于未单独设置刷新间隔的订阅源；修改后立即生效。')"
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
          <p class="st-hint">{{ t("最小 1 分钟，按整数分钟设置，默认 360 分钟（6 小时）；当前为 {interval}。", { interval: defaultIntervalLabel }) }}</p>
        </div>
      </form>
      <template #footer>
        <UiButton variant="quiet" size="sm" :disabled="savingDefault" @click="closeDefaultSettings">{{ t("取消") }}</UiButton>
        <UiButton type="submit" form="agg-default-refresh-form" variant="primary" size="sm" :loading="savingDefault">
          <template v-if="!savingDefault">{{ t("保存") }}</template>
          <template v-else>{{ t("保存中...") }}</template>
        </UiButton>
      </template>
    </UiDialog>

    <ConfirmDialog
      :open="pendingDelete !== null"
      :title="t('删除订阅源')"
      :message="pendingDelete ? t('确认删除订阅源「{name}」吗？聚合分组中对该订阅源的引用会一并移除。', { name: pendingDelete.name }) : ''"
      :confirm-label="t('删除订阅源')"
      :loading="deleting"
      @update:open="(value) => !value && (pendingDelete = null)"
      @confirm="confirmDelete"
    />
  </div>
</template>
