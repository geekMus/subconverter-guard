<script setup lang="ts">
import type {
  BackendAction,
  BackendHourBucket,
  BackendListResponse,
  BackendUpsert,
  BackendView,
  CacheStats,
  ConvertTestResponse,
  RoutingSettings,
} from "@shared/types";
import {
  ChevronDown,
  ChevronUp,
  Eraser,
  FlaskConical,
  Pencil,
  Play,
  Plus,
  RefreshCw,
  Save,
  Server,
  SlidersHorizontal,
  Trash2,
} from "lucide-vue-next";
import { computed, onBeforeUnmount, onMounted, reactive, ref, watch } from "vue";
import { api } from "../api";
import { useDraft } from "../composables/useDraft";
import { formatClock, formatFullTime, formatTime } from "../format";
import ConfirmDialog from "./ui/ConfirmDialog.vue";
import DraftSaveBar from "./ui/DraftSaveBar.vue";
import EmptyState from "./ui/EmptyState.vue";
import UiDialog from "./ui/UiDialog.vue";
import UiSelect from "./ui/UiSelect.vue";
import UiSwitch from "./ui/UiSwitch.vue";

const props = defineProps<{
  pool: BackendListResponse | null;
}>();

const emit = defineEmits<{
  refresh: [];
  notify: [msg: string, tone?: "ok" | "err"];
  dirtyChange: [dirty: boolean, count: number];
}>();

const STRATEGY_OPTIONS = [
  { value: "weighted_rr", label: "按权重轮流分配（推荐）" },
  { value: "least_latency", label: "优先最快的节点" },
  { value: "sticky", label: "固定使用同一节点" },
];
const STICKY_KEY_OPTIONS = [
  { value: "sub_id", label: "订阅 ID" },
  { value: "url", label: "订阅地址" },
  { value: "ip", label: "客户端 IP" },
];
const TARGET_OPTIONS = [
  { value: "clash", label: "clash" },
  { value: "clashr", label: "clashr" },
  { value: "surge", label: "surge" },
  { value: "v2ray", label: "v2ray" },
  { value: "singbox", label: "singbox" },
  { value: "quan", label: "quan" },
  { value: "mixed", label: "mixed" },
];

const showRouting = ref(false);
const savingRouting = ref(false);
const routingSavedAt = ref("");
const cacheStats = ref<CacheStats | null>(null);
const probingId = ref<number | null>(null);
const actionKey = ref<string | null>(null);
const togglingFields = reactive(new Set<string>());

const DEFAULT_ROUTING: RoutingSettings = {
  strategy: "weighted_rr",
  maxAttempts: 2,
  attemptTimeoutMs: 10000,
  totalTimeoutMs: 25000,
  probeIntervalSec: 15,
  failureThreshold: 3,
  cooldownSec: 30,
  stickyKey: "sub_id",
  canaryBackendId: null,
  canaryPercent: 0,
  cacheEnabled: false,
  cacheTtlSec: 60,
  cacheMaxEntries: 512,
  cacheMaxBodyBytes: 2 * 1024 * 1024,
  cacheStaleIfError: true,
};

const {
  draft: routingForm,
  dirty: routingDirty,
  dirtyCount: routingDirtyCount,
  commit: commitRouting,
  reset: resetRoutingForm,
  rebase: rebaseRouting,
} = useDraft<RoutingSettings>(DEFAULT_ROUTING);

watch(
  () => props.pool?.routing,
  (routing) => {
    if (!routing) return;
    // Never overwrite local edits when the pool refreshes (e.g. after a probe).
    if (routingDirty.value) rebaseRouting(routing);
    else commitRouting(routing);
  },
  { immediate: true },
);

watch(
  [routingDirty, routingDirtyCount],
  ([isDirty, count]) => emit("dirtyChange", isDirty, isDirty ? count : 0),
  { immediate: true },
);

onBeforeUnmount(() => emit("dirtyChange", false, 0));

const summary = computed(() => props.pool?.summary ?? null);
const backends = computed(() => props.pool?.items ?? []);

const strategyLabel = computed(
  () => STRATEGY_OPTIONS.find((o) => o.value === routingForm.strategy)?.label ?? routingForm.strategy,
);

const strategyShortLabel = computed(() => {
  const labels: Record<string, string> = {
    weighted_rr: "按权重轮流",
    least_latency: "优先最快节点",
    sticky: "固定节点",
  };
  return labels[routingForm.strategy] ?? "按权重轮流";
});

const timeoutSummary = computed(() => {
  const ms = routingForm.totalTimeoutMs;
  return ms >= 1000 && ms % 1000 === 0 ? `${ms / 1000} 秒` : `${ms} 毫秒`;
});

const canaryOptions = computed(() => [
  { value: "0", label: "不启用" },
  ...backends.value.map((b) => ({ value: String(b.id), label: b.name })),
]);
const canaryValue = computed({
  get: () => (routingForm.canaryBackendId ? String(routingForm.canaryBackendId) : "0"),
  set: (value: string) => {
    routingForm.canaryBackendId = value === "0" ? null : Number(value);
  },
});

const pinOptions = computed(() => [
  { value: "0", label: "自动选择" },
  ...backends.value.map((b) => ({ value: String(b.id), label: b.name })),
]);

const testForm = reactive({
  url: "",
  target: "clash",
  config: "",
  backendId: "0",
});
const testLoading = ref(false);
const testResult = ref<ConvertTestResponse | null>(null);
const testError = ref("");

function statusMeta(b: BackendView): { label: string; className: string } {
  if (!b.enabled) return { label: "已停用", className: "" };
  if (b.drain) return { label: "暂停接新请求", className: "st-pill--warn" };
  if (b.circuit === "open") return { label: "已自动暂停", className: "st-pill--danger" };
  if (b.circuit === "half_open") return { label: "正在尝试恢复", className: "st-pill--warn" };
  if (!b.online) return { label: "离线", className: "st-pill--danger" };
  return { label: "在线", className: "st-pill--ok" };
}

function outcomeLabel(outcome: string): string {
  const map: Record<string, string> = {
    success: "成功",
    client_error: "请求有误",
    http_5xx: "后端异常",
    rate_limited: "后端请求过多",
    timeout: "超时",
    connect_error: "连接失败",
    body_error: "返回内容读取失败",
  };
  return map[outcome] ?? outcome;
}

function outcomeTone(outcome: string): string {
  if (outcome === "success") return "st-pill--ok";
  if (outcome === "client_error") return "";
  if (outcome === "rate_limited") return "st-pill--warn";
  return "st-pill--danger";
}

function maxHourly(b: BackendView): number {
  return Math.max(1, ...b.hourly.slice(-12).map((h) => h.requests));
}

function hourlySlots(b: BackendView): BackendHourBucket[] {
  const recent = b.hourly.slice(-12);
  const slots: BackendHourBucket[] = [];
  for (let i = 0; i < 12 - recent.length; i++) {
    slots.push({ ts: 0, requests: 0, failures: 0 });
  }
  return [...slots, ...recent];
}

function formatLatency(b: BackendView): string {
  const value = b.ewmaLatencyMs ?? b.probeLatencyMs;
  if (value == null) return "—";
  return value === 0 ? "<1 ms" : `${value} ms`;
}

async function loadCacheStats() {
  try {
    cacheStats.value = await api.getCache();
  } catch {
    cacheStats.value = null;
  }
}

async function saveRouting() {
  if (savingRouting.value || !routingDirty.value) return;
  savingRouting.value = true;
  try {
    const saved = await api.saveRouting({ ...routingForm });
    commitRouting(saved);
    routingSavedAt.value = formatClock(Date.now());
    emit("notify", "分配与缓存设置已保存并生效", "ok");
    emit("refresh");
    await loadCacheStats();
  } catch (err) {
    emit("notify", `保存设置失败：${err instanceof Error ? err.message : "未知错误"}`, "err");
  } finally {
    savingRouting.value = false;
  }
}

function resetRouting() {
  if (savingRouting.value || !routingDirty.value) return;
  resetRoutingForm();
  emit("notify", "已放弃未保存的分配与缓存修改", "ok");
}

async function purgeCache() {
  try {
    const res = await api.purgeCache();
    emit("notify", `已清除缓存 ${res.purged} 条`, "ok");
    await loadCacheStats();
  } catch (err) {
    emit("notify", `清除缓存失败：${err instanceof Error ? err.message : "未知错误"}`, "err");
  }
}

async function toggleField(backend: BackendView, field: "enabled" | "drain") {
  const key = `${field}:${backend.id}`;
  if (togglingFields.has(key)) return;
  togglingFields.add(key);
  try {
    await api.updateBackend(backend.id, { [field]: !backend[field] });
    emit("notify", `已更新节点「${backend.name}」`, "ok");
    emit("refresh");
  } catch (err) {
    emit("notify", `更新节点失败：${err instanceof Error ? err.message : "未知错误"}`, "err");
  } finally {
    togglingFields.delete(key);
  }
}

async function probe(backend: BackendView) {
  probingId.value = backend.id;
  try {
    const res = await api.probeBackend(backend.id);
    if (res.ok) {
      emit(
        "notify",
        `${backend.name} 连接正常：${res.version ?? "未知版本"}（${res.latencyMs ?? 0} ms）`,
        "ok",
      );
    } else {
      emit("notify", `${backend.name} 连接失败：${res.error ?? "未知错误"}`, "err");
    }
    emit("refresh");
  } catch (err) {
    emit("notify", `连接测试失败：${err instanceof Error ? err.message : "未知错误"}`, "err");
  } finally {
    probingId.value = null;
  }
}

async function runAction(backend: BackendView, action: BackendAction, label: string) {
  actionKey.value = `${backend.id}:${action}`;
  try {
    const res = await api.backendActionOne(backend.id, action);
    if (res.ok) {
      emit("notify", `${backend.name} ${label}成功：${res.body || "已完成"}`, "ok");
    } else {
      emit("notify", `${backend.name} ${label}失败（状态码 ${res.status}）：${res.body}`, "err");
    }
    emit("refresh");
    await loadCacheStats();
  } catch (err) {
    emit("notify", `${label}出错：${err instanceof Error ? err.message : "未知错误"}`, "err");
  } finally {
    actionKey.value = null;
  }
}

async function runAllAction(action: BackendAction, label: string) {
  actionKey.value = `all:${action}`;
  try {
    const res = await api.backendActionAll(action);
    const okCount = res.results.filter((r) => r.ok).length;
    const failed = res.results.length - okCount;
    if (res.ok) {
      emit("notify", `全部节点${label}成功（${okCount}/${res.results.length}）`, "ok");
    } else {
      emit("notify", `${label}完成：${okCount} 成功，${failed} 失败`, "err");
    }
    emit("refresh");
    await loadCacheStats();
  } catch (err) {
    emit("notify", `${label}出错：${err instanceof Error ? err.message : "未知错误"}`, "err");
  } finally {
    actionKey.value = null;
  }
}

const modal = reactive({
  open: false,
  mode: "create" as "create" | "edit",
  id: null as number | null,
  name: "",
  url: "",
  token: "",
  clearToken: false,
  hasToken: false,
  weight: 1,
  enabled: true,
  drain: false,
  timeoutMs: 0,
  tags: "",
  submitting: false,
  error: "",
});

function openCreate() {
  Object.assign(modal, {
    open: true,
    mode: "create",
    id: null,
    name: "",
    url: "http://127.0.0.1:25500",
    token: "",
    clearToken: false,
    hasToken: false,
    weight: 1,
    enabled: true,
    drain: false,
    timeoutMs: 0,
    tags: "",
    submitting: false,
    error: "",
  });
}

function openEdit(backend: BackendView) {
  Object.assign(modal, {
    open: true,
    mode: "edit",
    id: backend.id,
    name: backend.name,
    url: backend.url,
    token: "",
    clearToken: false,
    hasToken: backend.hasToken,
    weight: backend.weight,
    enabled: backend.enabled,
    drain: backend.drain,
    timeoutMs: backend.timeoutMs ?? 0,
    tags: backend.tags,
    submitting: false,
    error: "",
  });
}

async function submitModal() {
  if (!modal.name.trim()) {
    modal.error = "请输入节点名称";
    return;
  }
  if (!modal.url.trim()) {
    modal.error = "请输入后端地址";
    return;
  }
  modal.submitting = true;
  modal.error = "";
  try {
    const payload: BackendUpsert = {
      name: modal.name.trim(),
      url: modal.url.trim(),
      weight: Number(modal.weight) || 1,
      enabled: modal.enabled,
      drain: modal.drain,
      timeoutMs: Number(modal.timeoutMs) || 0,
      tags: modal.tags.trim(),
    };
    if (modal.mode === "create") {
      if (modal.token.trim()) payload.token = modal.token.trim();
      await api.createBackend(payload);
      emit("notify", `已添加节点：${payload.name}`, "ok");
    } else if (modal.id !== null) {
      if (modal.clearToken) payload.token = "";
      else if (modal.token.trim()) payload.token = modal.token.trim();
      await api.updateBackend(modal.id, payload);
      emit("notify", `已更新节点：${payload.name}`, "ok");
    }
    modal.open = false;
    emit("refresh");
  } catch (err) {
    modal.error = err instanceof Error ? err.message : "保存失败";
  } finally {
    modal.submitting = false;
  }
}

const pendingDelete = ref<BackendView | null>(null);
const deleting = ref(false);

async function confirmDelete() {
  const target = pendingDelete.value;
  if (!target) return;
  deleting.value = true;
  try {
    await api.deleteBackend(target.id);
    pendingDelete.value = null;
    emit("notify", `已删除节点：${target.name}`, "ok");
    emit("refresh");
  } catch (err) {
    emit("notify", `删除失败：${err instanceof Error ? err.message : "未知错误"}`, "err");
  } finally {
    deleting.value = false;
  }
}

async function runConvertTest() {
  if (!testForm.url.trim()) {
    testError.value = "请输入要测试的订阅地址";
    testResult.value = null;
    return;
  }
  testLoading.value = true;
  testError.value = "";
  try {
    testResult.value = await api.convertTest({
      url: testForm.url.trim(),
      target: testForm.target,
      config: testForm.config.trim() || undefined,
      backendId: testForm.backendId === "0" ? null : Number(testForm.backendId),
    });
  } catch (err) {
    testResult.value = null;
    testError.value = err instanceof Error ? err.message : "测试失败";
    emit("notify", `测试失败：${testError.value}`, "err");
  } finally {
    testLoading.value = false;
  }
}

onMounted(() => {
  loadCacheStats();
});
</script>

<template>
  <div class="st-page">
    <DraftSaveBar
      v-if="routingDirty"
      :dirty="routingDirty"
      :dirty-count="routingDirtyCount"
      :saving="savingRouting"
      :saved-at="routingSavedAt"
      hint="分配与缓存设置修改后，点击右侧按钮保存才会生效"
      save-label="保存分配设置"
      @save="saveRouting"
      @reset="resetRouting"
    />

    <div class="st-card st-toolbar-card">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <p class="st-page-note">多个 subconverter 后端节点，按权重分配，出错自动切换</p>
        <div class="flex flex-wrap items-center gap-2">
          <button
            type="button"
            class="st-btn st-btn--quiet st-btn--sm"
            :disabled="actionKey !== null"
            @click="runAllAction('readconf', '重新加载配置')"
          >
            <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': actionKey === 'all:readconf' }" />
            全部重新加载配置
          </button>
          <button
            type="button"
            class="st-btn st-btn--quiet st-btn--sm"
            :disabled="actionKey !== null"
            @click="runAllAction('flushcache', '清除缓存')"
          >
            <Eraser class="h-3.5 w-3.5" />
            全部清除缓存
          </button>
          <button type="button" class="st-btn st-btn--primary st-btn--sm" @click="openCreate">
            <Plus class="h-3.5 w-3.5" />
            添加节点
          </button>
        </div>
      </div>
    </div>

    <!-- Summary -->
    <section class="st-card st-stats-card" aria-label="后端池概览指标">
      <div class="st-stats-grid">
        <div class="st-stat-cell">
          <p class="st-stat-label">在线节点</p>
          <p class="st-stat-value">
            {{ summary?.healthy ?? 0 }}
            <span class="st-stat-value__unit">/ {{ summary?.enabled ?? 0 }}</span>
          </p>
          <p class="st-stat-meta">共 {{ summary?.total ?? 0 }} 个节点</p>
        </div>
        <div class="st-stat-cell">
          <p class="st-stat-label">分配方式</p>
          <p class="st-stat-value st-stat-value--compact">{{ strategyShortLabel }}</p>
          <p class="st-stat-meta">
            最多尝试 {{ routingForm.maxAttempts }} 次 · 总超时 {{ timeoutSummary }}
          </p>
        </div>
        <div class="st-stat-cell">
          <p class="st-stat-label">暂停节点</p>
          <p class="st-stat-value">
            {{ summary?.openCircuit ?? 0 }}
            <span class="st-stat-value__unit">/ {{ summary?.draining ?? 0 }}</span>
          </p>
          <p class="st-stat-meta">自动暂停 / 手动暂停</p>
        </div>
        <div class="st-stat-cell">
          <p class="st-stat-label">正在处理</p>
          <p class="st-stat-value">{{ summary?.activeRequests ?? 0 }}</p>
          <p class="st-stat-meta">
            缓存 {{ routingForm.cacheEnabled ? "已开启" : "已关闭" }} · {{ cacheStats?.entries ?? 0 }} 条
          </p>
        </div>
      </div>
    </section>

    <!-- Routing & cache -->
    <section class="st-card p-4 sm:p-5">
      <div class="flex flex-wrap items-center justify-between gap-3">
        <div class="flex items-center gap-2.5">
          <div
            class="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl bg-brand-soft text-brand-text"
          >
            <SlidersHorizontal class="h-4 w-4" />
          </div>
          <div>
            <div class="flex flex-wrap items-center gap-2">
              <h3 class="font-display text-[0.95rem] font-semibold text-ink">分配与缓存设置</h3>
              <span v-if="routingDirty" class="st-pill st-pill--warn">有未保存修改</span>
            </div>
            <p class="mt-0.5 text-xs text-ink-3">
              {{ strategyShortLabel }} · 最多尝试 {{ routingForm.maxAttempts }} 次 · 缓存{{
                routingForm.cacheEnabled ? "已开启（仅内存）" : "已关闭"
              }}
            </p>
          </div>
        </div>
        <div class="flex flex-wrap items-center gap-2">
          <button type="button" class="st-btn st-btn--quiet st-btn--sm" @click="purgeCache">
            <Eraser class="h-3.5 w-3.5" />
            清除缓存
          </button>
          <button
            type="button"
            class="st-btn st-btn--quiet st-btn--sm"
            @click="showRouting = !showRouting"
          >
            {{ showRouting ? "收起设置" : "展开设置" }}
            <ChevronUp v-if="showRouting" class="h-3.5 w-3.5" />
            <ChevronDown v-else class="h-3.5 w-3.5" />
          </button>
        </div>
      </div>

      <div
        v-if="cacheStats"
        class="mt-4 flex flex-wrap items-center gap-x-4 gap-y-1.5 rounded-field border border-line bg-soft px-3 py-2 text-[11px] text-ink-3"
      >
        <span>已缓存 <strong class="mono text-ink">{{ cacheStats.entries }}</strong> / {{ cacheStats.maxEntries }} 条</span>
        <span>直接复用 <strong class="mono text-ok">{{ cacheStats.hits }}</strong></span>
        <span>重新请求 <strong class="mono text-ink">{{ cacheStats.misses }}</strong></span>
        <span>同时请求合并 <strong class="mono text-brand-text">{{ cacheStats.coalesced }}</strong></span>
        <span>过期缓存兜底 <strong class="mono text-warn">{{ cacheStats.staleHits }}</strong></span>
        <span>超出容量清理 <strong class="mono text-ink">{{ cacheStats.evictions }}</strong></span>
      </div>

      <form
        v-if="showRouting"
        class="mt-5 space-y-5 border-t border-line pt-5"
        @submit.prevent="saveRouting"
      >
        <div class="grid grid-cols-1 gap-4 sm:grid-cols-2 lg:grid-cols-3">
          <div>
            <label class="st-label">分配方式</label>
            <UiSelect v-model="routingForm.strategy" :options="STRATEGY_OPTIONS" />
            <p class="st-hint">权重越高，分到的请求越多</p>
          </div>
          <div>
            <label class="st-label">固定依据（固定节点时生效）</label>
            <UiSelect v-model="routingForm.stickyKey" :options="STICKY_KEY_OPTIONS" />
            <p class="st-hint">同一来源固定使用同一节点</p>
          </div>
          <div>
            <label class="st-label">最多尝试次数</label>
            <input
              v-model.number="routingForm.maxAttempts"
              type="number"
              min="1"
              max="5"
              class="field mono"
            />
            <p class="st-hint">含首次请求，默认 2 次</p>
          </div>
          <div>
            <label class="st-label">单次请求超时（毫秒）</label>
            <input
              v-model.number="routingForm.attemptTimeoutMs"
              type="number"
              min="500"
              max="120000"
              class="field mono"
            />
          </div>
          <div>
            <label class="st-label">总等待上限（毫秒）</label>
            <input
              v-model.number="routingForm.totalTimeoutMs"
              type="number"
              min="500"
              max="300000"
              class="field mono"
            />
            <p class="st-hint">所有尝试共用该时间</p>
          </div>
          <div>
            <label class="st-label">自动检测间隔（秒）</label>
            <input
              v-model.number="routingForm.probeIntervalSec"
              type="number"
              min="5"
              max="3600"
              class="field mono"
            />
          </div>
          <div>
            <label class="st-label">连续失败多少次后自动暂停</label>
            <input
              v-model.number="routingForm.failureThreshold"
              type="number"
              min="1"
              max="100"
              class="field mono"
            />
          </div>
          <div>
            <label class="st-label">暂停后等待恢复（秒）</label>
            <input
              v-model.number="routingForm.cooldownSec"
              type="number"
              min="1"
              max="3600"
              class="field mono"
            />
          </div>
          <div>
            <label class="st-label">试用节点</label>
            <UiSelect v-model="canaryValue" :options="canaryOptions" />
          </div>
          <div>
            <label class="st-label">试用比例（%）</label>
            <input
              v-model.number="routingForm.canaryPercent"
              type="number"
              min="0"
              max="100"
              class="field mono"
            />
            <p class="st-hint">按订阅 ID 分配，比例内的订阅优先使用该节点</p>
          </div>
        </div>

        <div class="grid grid-cols-1 gap-4 border-t border-line pt-5 sm:grid-cols-2 lg:grid-cols-4">
          <div class="flex items-start justify-between gap-3 sm:col-span-2 lg:col-span-1">
            <div>
              <div class="text-[0.82rem] font-medium text-ink">缓存转换结果</div>
              <p class="st-hint mt-1">仅保存在内存中，重启后清空</p>
            </div>
            <UiSwitch v-model="routingForm.cacheEnabled" label="缓存转换结果" />
          </div>
          <div>
            <label class="st-label">缓存有效期（秒）</label>
            <input
              v-model.number="routingForm.cacheTtlSec"
              type="number"
              min="1"
              max="86400"
              class="field mono"
              :disabled="!routingForm.cacheEnabled"
            />
          </div>
          <div>
            <label class="st-label">最多缓存条数</label>
            <input
              v-model.number="routingForm.cacheMaxEntries"
              type="number"
              min="1"
              max="10000"
              class="field mono"
              :disabled="!routingForm.cacheEnabled"
            />
          </div>
          <div>
            <label class="st-label">单条结果最大体积（字节）</label>
            <input
              v-model.number="routingForm.cacheMaxBodyBytes"
              type="number"
              min="1024"
              max="67108864"
              class="field mono"
              :disabled="!routingForm.cacheEnabled"
            />
          </div>
          <div class="flex items-start justify-between gap-3 sm:col-span-2 lg:col-span-4">
            <div>
              <div class="text-[0.82rem] font-medium text-ink">全部后端故障时返回上次成功缓存</div>
              <p class="st-hint mt-1">后端全部出错时返回旧缓存（最多保留 10 倍有效期，至少 1 小时）</p>
            </div>
            <UiSwitch
              v-model="routingForm.cacheStaleIfError"
              :disabled="!routingForm.cacheEnabled"
              label="故障时返回旧缓存"
            />
          </div>
        </div>

      </form>
    </section>

    <!-- Backend cards -->
    <div v-if="backends.length > 0" class="st-auto-grid">
      <div v-for="b in backends" :key="b.id" class="st-card flex flex-col p-5">
        <div class="flex items-start justify-between gap-3">
          <div class="flex min-w-0 items-center gap-2.5">
            <div
              class="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl border border-line bg-soft text-ink-2"
            >
              <Server class="h-4 w-4" />
            </div>
            <div class="min-w-0">
              <div class="flex flex-wrap items-center gap-2">
                <h3 class="truncate font-display text-[0.98rem] font-semibold text-ink">
                  {{ b.name }}
                </h3>
                <span v-if="b.tags" class="st-pill">{{ b.tags }}</span>
              </div>
              <p class="mono mt-0.5 truncate text-[11px] text-ink-3" :title="b.url">{{ b.url }}</p>
            </div>
          </div>
          <span class="st-pill st-pill--dot shrink-0" :class="statusMeta(b).className">
            {{ statusMeta(b).label }}
          </span>
        </div>

        <div class="mt-4 grid grid-cols-4 gap-2 rounded-field border border-line bg-soft p-3 text-center">
          <div>
            <div class="text-[10px] text-ink-3">请求</div>
            <div class="mono mt-0.5 text-sm font-medium text-ink">{{ b.requests }}</div>
          </div>
          <div>
            <div class="text-[10px] text-ink-3">失败</div>
            <div class="mono mt-0.5 text-sm font-medium" :class="b.failures > 0 ? 'text-danger' : 'text-ink'">
              {{ b.failures }}
            </div>
          </div>
          <div title="其他节点失败后，改由本节点处理的次数">
            <div class="text-[10px] text-ink-3">接手</div>
            <div class="mono mt-0.5 text-sm font-medium text-ink">{{ b.failoversIn }}</div>
          </div>
          <div>
            <div class="text-[10px] text-ink-3">延迟</div>
            <div class="mono mt-0.5 text-sm font-medium text-ink">{{ formatLatency(b) }}</div>
          </div>
        </div>

        <div class="mt-3 flex items-end justify-between gap-3">
          <div class="flex min-w-0 flex-1 items-end gap-[3px]" style="height: 26px">
            <div
              v-for="(h, idx) in hourlySlots(b)"
              :key="h.ts || 'empty-' + idx"
              class="w-[5px] shrink-0 rounded-t-[2px]"
              :class="
                h.requests === 0
                  ? 'bg-line'
                  : h.failures > 0
                    ? 'bg-danger/70'
                    : 'bg-[var(--st-chart-1)] opacity-75'
              "
              :style="{ height: (h.requests === 0 ? 2 : Math.max(4, Math.round((h.requests / maxHourly(b)) * 26))) + 'px' }"
              :title="h.requests > 0 ? `${formatTime(h.ts)} · ${h.requests} 次请求 / ${h.failures} 次失败` : undefined"
            />
          </div>
          <span class="shrink-0 text-[10.5px] text-ink-3" title="权重越高，分到的请求越多">
            权重 {{ b.weight }}
            <template v-if="b.timeoutMs"> · 超时 {{ b.timeoutMs }} ms</template>
          </span>
        </div>

        <div class="mt-3 flex flex-wrap items-center gap-x-4 gap-y-2 border-t border-line pt-3 text-[11px] text-ink-3">
          <span class="flex items-center gap-2">
            <UiSwitch
              :model-value="b.enabled"
              :disabled="togglingFields.has('enabled:' + b.id)"
              :label="b.enabled ? '停用节点' : '启用节点'"
              @update:model-value="toggleField(b, 'enabled')"
            />
            启用
          </span>
          <span class="flex items-center gap-2">
            <UiSwitch
              :model-value="b.drain"
              :disabled="!b.enabled || togglingFields.has('drain:' + b.id)"
              label="暂停接新请求"
              @update:model-value="toggleField(b, 'drain')"
            />
            暂停接新请求
          </span>
          <span v-if="b.version" class="mono truncate">版本 {{ b.version }}</span>
          <span v-if="b.checkedAt" class="shrink-0">最近检测 {{ formatTime(b.checkedAt) }}</span>
        </div>

        <p
          v-if="b.lastError"
          class="mt-3 rounded-field bg-danger-soft px-3 py-2 text-[11px] leading-relaxed break-all text-danger"
        >
          最近错误：{{ b.lastError }}
        </p>

        <div class="mt-4 flex flex-wrap items-center gap-1.5">
          <button
            type="button"
            class="st-btn st-btn--quiet st-btn--sm h-8 px-2.5"
            :disabled="probingId === b.id"
            @click="probe(b)"
          >
            <Play class="h-3 w-3" />
            {{ probingId === b.id ? "测试中" : "测试连接" }}
          </button>
          <button
            type="button"
            class="st-btn st-btn--ghost st-btn--sm h-8 px-2.5"
            :disabled="actionKey !== null"
            @click="runAction(b, 'readconf', '重新加载配置')"
          >
            {{ actionKey === `${b.id}:readconf` ? "执行中" : "重新加载配置" }}
          </button>
          <button
            type="button"
            class="st-btn st-btn--ghost st-btn--sm h-8 px-2.5"
            :disabled="actionKey !== null"
            @click="runAction(b, 'refreshrules', '刷新规则')"
          >
            {{ actionKey === `${b.id}:refreshrules` ? "执行中" : "刷新规则" }}
          </button>
          <button
            type="button"
            class="st-btn st-btn--ghost st-btn--sm h-8 px-2.5"
            :disabled="actionKey !== null"
            @click="runAction(b, 'flushcache', '清除缓存')"
          >
            {{ actionKey === `${b.id}:flushcache` ? "执行中" : "清除缓存" }}
          </button>
          <span class="ml-auto flex items-center gap-0.5">
            <button
              type="button"
              class="st-icon-btn h-8 w-8"
              title="编辑节点"
              aria-label="编辑节点"
              @click="openEdit(b)"
            >
              <Pencil class="h-3.5 w-3.5" />
            </button>
            <button
              type="button"
              class="st-icon-btn st-icon-btn--danger h-8 w-8"
              title="删除节点"
              aria-label="删除节点"
              @click="pendingDelete = b"
            >
              <Trash2 class="h-3.5 w-3.5" />
            </button>
          </span>
        </div>
      </div>
    </div>
    <div v-else class="st-card">
      <EmptyState
        :icon="Server"
        title="尚未配置后端节点"
        description="添加 subconverter 后端后即可开始分配请求"
      >
        <template #action>
          <button type="button" class="st-btn st-btn--primary st-btn--sm" @click="openCreate">
            <Plus class="h-3.5 w-3.5" />
            添加节点
          </button>
        </template>
      </EmptyState>
    </div>

    <!-- Convert test console -->
    <section class="st-card p-5 sm:p-6">
      <div class="flex items-start gap-3">
        <div
          class="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl bg-brand-soft text-brand-text"
        >
          <FlaskConical class="h-4 w-4" />
        </div>
        <div>
          <h3 class="font-display text-[0.95rem] font-semibold text-ink">转换测试台</h3>
          <p class="mt-0.5 text-xs leading-relaxed text-ink-3">
            测试订阅转换结果、耗时和自动切换，不写入日志，不受黑名单和频率限制影响
          </p>
        </div>
      </div>

      <form class="mt-5 grid grid-cols-1 gap-4 border-t border-line pt-5 sm:grid-cols-2 lg:grid-cols-12" @submit.prevent="runConvertTest">
        <div class="sm:col-span-2 lg:col-span-5">
          <label class="st-label">订阅地址</label>
          <input
            v-model="testForm.url"
            type="url"
            placeholder="https://airport.example.com/api/v1/subscribe?token=..."
            class="field mono"
          />
        </div>
        <div class="lg:col-span-2">
          <label class="st-label">转换格式</label>
          <UiSelect v-model="testForm.target" :options="TARGET_OPTIONS" />
        </div>
        <div class="sm:col-span-2 lg:col-span-3">
          <label class="st-label">远程配置（可选）</label>
          <input
            v-model="testForm.config"
            type="url"
            placeholder="https://example.com/config.ini"
            class="field mono"
          />
        </div>
        <div class="lg:col-span-2">
          <label class="st-label">指定节点</label>
          <UiSelect v-model="testForm.backendId" :options="pinOptions" />
        </div>
        <div class="flex items-center justify-end gap-2 sm:col-span-2 lg:col-span-12">
          <button type="submit" class="st-btn st-btn--primary" :disabled="testLoading">
            <Play class="h-4 w-4" />
            {{ testLoading ? "测试中..." : "开始测试转换" }}
          </button>
        </div>
      </form>

      <p v-if="testError" class="mt-4 rounded-field bg-danger-soft px-3 py-2 text-xs text-danger">
        {{ testError }}
      </p>

      <div v-if="testResult" class="mt-4 space-y-3 rounded-card border border-line bg-soft p-4 text-xs">
        <div class="flex flex-wrap items-center gap-2">
          <span class="st-pill st-pill--dot" :class="testResult.ok ? 'st-pill--ok' : 'st-pill--danger'">
            {{ testResult.ok ? "转换成功" : "转换失败" }}
          </span>
          <span class="st-pill">状态码 <span class="mono text-ink">{{ testResult.status }}</span></span>
          <span class="st-pill">耗时 <span class="mono text-ink">{{ testResult.latencyMs }} ms</span></span>
          <span v-if="testResult.backendName" class="st-pill">
            节点 <span class="text-ink">{{ testResult.backendName }}</span>
          </span>
          <span class="st-pill">返回大小 <span class="mono text-ink">{{ testResult.bodyBytes }} B</span></span>
        </div>

        <div v-if="testResult.attempts.length > 0" class="space-y-1.5">
          <div class="st-rule-title">尝试过程</div>
          <div
            v-for="(attempt, idx) in testResult.attempts"
            :key="idx"
            class="flex flex-wrap items-center gap-2 rounded-field border border-line bg-surface px-3 py-2"
          >
            <span class="mono text-[10px] text-ink-3">#{{ idx + 1 }}</span>
            <span class="text-ink">{{ attempt.backendName }}</span>
            <span class="st-pill st-pill--dot" :class="outcomeTone(attempt.outcome)">
              {{ outcomeLabel(attempt.outcome) }}
            </span>
            <span v-if="attempt.status" class="mono text-ink-2">{{ attempt.status }}</span>
            <span class="mono text-ink-3">{{ attempt.latencyMs }} ms</span>
            <span v-if="attempt.error" class="min-w-0 flex-1 truncate text-[11px] text-danger" :title="attempt.error">
              {{ attempt.error }}
            </span>
          </div>
        </div>

        <div>
          <div class="st-rule-title mb-2">返回内容预览（前 2 KB）</div>
          <pre
            class="st-code-block max-h-64 overflow-auto !bg-surface text-[11px] leading-relaxed whitespace-pre-wrap"
          >{{ testResult.preview || "(没有返回内容)" }}</pre>
        </div>
      </div>
    </section>

    <!-- Add/Edit modal -->
    <UiDialog
      :open="modal.open"
      :title="modal.mode === 'create' ? '添加后端节点' : `编辑节点 · ${modal.name}`"
      description="保存后立即生效"
      size="md"
      @update:open="(value) => !value && (modal.open = false)"
    >
      <template #icon>
        <div
          class="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl bg-brand-soft text-brand-text"
        >
          <Server class="h-4 w-4" />
        </div>
      </template>
      <form class="space-y-4 overflow-y-auto p-5 sm:p-6" @submit.prevent="submitModal">
        <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
          <div>
            <label class="st-label">节点名称</label>
            <input v-model="modal.name" type="text" placeholder="例如 主力-东京" class="field" />
          </div>
          <div>
            <label class="st-label">权重（1–100）</label>
            <input v-model.number="modal.weight" type="number" min="1" max="100" class="field mono" />
            <p class="st-hint">数值越大，分到的请求越多</p>
          </div>
          <div class="sm:col-span-2">
            <label class="st-label">后端地址</label>
            <input
              v-model="modal.url"
              type="url"
              placeholder="http://127.0.0.1:25500"
              class="field mono"
            />
          </div>
          <div class="sm:col-span-2">
            <label class="st-label">
              访问 Token（可选）
            </label>
            <input
              v-model="modal.token"
              type="password"
              autocomplete="new-password"
              :disabled="modal.clearToken"
              :placeholder="
                modal.mode === 'edit' && modal.hasToken && !modal.clearToken
                  ? '留空则保持现有 Token 不变'
                  : '填写 subconverter 的 api_access_token，没有可留空'
              "
              class="field mono"
            />
            <div v-if="modal.mode === 'edit' && modal.hasToken" class="mt-2 flex items-center justify-between gap-2">
              <p class="st-hint !mt-0">Token 仅保存在服务端，不会明文显示</p>
              <button
                type="button"
                class="st-btn st-btn--ghost st-btn--sm h-7 px-2 text-[0.72rem]"
                @click="modal.clearToken = !modal.clearToken"
              >
                {{ modal.clearToken ? "取消清除" : "清除已保存 Token" }}
              </button>
            </div>
          </div>
          <div>
            <label class="st-label">单独设置超时（毫秒，填 0 使用全局设置）</label>
            <input
              v-model.number="modal.timeoutMs"
              type="number"
              min="0"
              max="120000"
              class="field mono"
            />
          </div>
          <div>
            <label class="st-label">标签（可选）</label>
            <input v-model="modal.tags" type="text" placeholder="例如 东京 / 高配 / 备用" class="field" />
          </div>
        </div>

        <div class="flex flex-wrap items-center gap-6 border-t border-line pt-4">
          <label class="flex items-center gap-2.5 text-xs text-ink-2">
            <UiSwitch v-model="modal.enabled" label="启用节点" />
            启用
          </label>
          <label class="flex items-center gap-2.5 text-xs text-ink-2">
            <UiSwitch v-model="modal.drain" :disabled="!modal.enabled" label="暂停接新请求" />
            暂停接新请求（不参与分流，保留节点配置）
          </label>
        </div>

        <p v-if="modal.error" class="rounded-field bg-danger-soft px-3 py-2 text-xs font-medium text-danger">
          {{ modal.error }}
        </p>

        <div class="flex items-center justify-end gap-2 border-t border-line pt-4">
          <button
            type="button"
            class="st-btn st-btn--quiet st-btn--sm"
            :disabled="modal.submitting"
            @click="modal.open = false"
          >
            取消
          </button>
          <button type="submit" class="st-btn st-btn--primary st-btn--sm" :disabled="modal.submitting">
            <Save class="h-3.5 w-3.5" />
            {{ modal.submitting ? "保存中..." : modal.mode === "create" ? "添加节点" : "保存修改" }}
          </button>
        </div>
      </form>
    </UiDialog>

    <ConfirmDialog
      :open="pendingDelete !== null"
      title="删除后端节点"
      :message="pendingDelete ? `确认删除节点「${pendingDelete.name}」（${pendingDelete.url}）吗？删除后会立即从后端节点列表中移除。` : ''"
      confirm-label="删除节点"
      :loading="deleting"
      @update:open="(value) => !value && (pendingDelete = null)"
      @confirm="confirmDelete"
    />
  </div>
</template>
