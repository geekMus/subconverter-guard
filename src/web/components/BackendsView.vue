<script setup lang="ts">
import type {
  BackendAction,
  BackendCapabilities,
  BackendHourBucket,
  BackendListResponse,
  BackendUpsert,
  BackendView,
  CacheStats,
  ConverterInstanceView,
  RoutingSettings,
} from "@shared/types";
import {
  ChevronDown,
  ChevronUp,
  Eraser,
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
import { formatLatencyMs, formatTime } from "../format";
import ConfirmDialog from "./ui/ConfirmDialog.vue";
import DraftSaveBar from "./ui/DraftSaveBar.vue";
import EmptyState from "./ui/EmptyState.vue";
import UiButton from "./ui/UiButton.vue";
import UiDialog from "./ui/UiDialog.vue";
import UiSegmented from "./ui/UiSegmented.vue";
import UiSelect from "./ui/UiSelect.vue";
import UiSwitch from "./ui/UiSwitch.vue";

const props = defineProps<{
  pool: BackendListResponse | null;
  loading?: boolean;
}>();

const emit = defineEmits<{
  refresh: [];
  notify: [msg: string, tone?: "ok" | "err"];
  dirtyChange: [dirty: boolean, count: number];
  manageConverters: [];
  openRouting: [];
}>();

const STRATEGY_OPTIONS = [
  { value: "weighted_rr", label: "按权重轮流分配（推荐）" },
  { value: "least_latency", label: "优先最快的后端" },
  { value: "sticky", label: "固定使用同一后端" },
];
const STICKY_KEY_OPTIONS = [
  { value: "sub_id", label: "订阅 ID" },
  { value: "url", label: "订阅地址" },
  { value: "ip", label: "客户端 IP" },
];
const showRouting = ref(false);
const savingRouting = ref(false);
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
  capabilityFilterEnabled: true,
  rules: [],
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
    least_latency: "优先最快后端",
    sticky: "固定后端",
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

function statusMeta(b: BackendView): { label: string; className: string } {
  if (!b.enabled) return { label: "已停用", className: "" };
  if (b.drain) return { label: "暂停接新请求", className: "st-pill--warn" };
  if (b.circuit === "open") return { label: "已自动暂停", className: "st-pill--danger" };
  if (b.circuit === "half_open") return { label: "正在尝试恢复", className: "st-pill--warn" };
  if (!b.online) return { label: "离线", className: "st-pill--danger" };
  return { label: "在线", className: "st-pill--ok" };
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
  return formatLatencyMs(b.ewmaLatencyMs ?? b.probeLatencyMs);
}

function capabilityLine(b: BackendView): string {
  const caps = b.capabilities;
  if (!caps || (caps.targets.length === 0 && caps.features.length === 0)) return "能力：未配置（通配）";
  const brief = (items: string[]) =>
    items.slice(0, 3).join(" / ") + (items.length > 3 ? " +" + (items.length - 3) : "");
  const parts: string[] = [];
  if (caps.targets.length > 0) parts.push(brief(caps.targets));
  if (caps.features.length > 0) parts.push("特性 " + brief(caps.features));
  return "能力：" + parts.join(" · ");
}

function displayTags(b: BackendView): string {
  const skip = new Set(["managed", "subconverter", "adapter", (b.engine || "subconverter").toLowerCase()]);
  return b.tags
    .split(/[,\s，]+/)
    .map((tag) => tag.trim())
    .filter((tag) => tag && !skip.has(tag.toLowerCase()))
    .join(", ");
}

function capabilityTitle(b: BackendView): string {
  const caps = b.capabilities;
  if (!caps || (caps.targets.length === 0 && caps.features.length === 0)) return "未配置能力画像（在基础过滤中作为通配后端）";
  const parts: string[] = [];
  if (caps.targets.length > 0) parts.push("格式：" + caps.targets.join(" / "));
  if (caps.features.length > 0) parts.push("特性：" + caps.features.join(" / "));
  return parts.join("；");
}

function friendlyBackendError(raw: string): string {
  const text = raw.trim();
  if (!text) return "";
  if (/error sending request/i.test(text)) return "连接失败（后端无响应）";
  if (/connection refused/i.test(text)) return "连接被拒绝（端口未监听）";
  if (/timed?\s*out|timeout/i.test(text)) return "连接超时";
  if (/dns error|failed to lookup/i.test(text)) return "域名解析失败";
  if (/certificate|unknown issuer/i.test(text)) return "TLS 证书校验失败";
  return text;
}

function inRange(value: unknown, min: number, max: number): boolean {
  return typeof value === "number" && Number.isInteger(value) && value >= min && value <= max;
}

function routingProblem(): string | null {
  const f = routingForm;
  if (!inRange(f.maxAttempts, 1, 5)) return "最多尝试次数需为 1–5 的整数";
  if (!inRange(f.attemptTimeoutMs, 500, 120000)) return "单次请求超时需为 500–120000 毫秒";
  if (!inRange(f.totalTimeoutMs, 500, 600000)) return "总等待上限需为 500–600000 毫秒";
  if (f.totalTimeoutMs < f.attemptTimeoutMs) return "总等待上限不能小于单次请求超时";
  if (!inRange(f.probeIntervalSec, 5, 3600)) return "自动检测间隔需为 5–3600 秒";
  if (!inRange(f.failureThreshold, 1, 100)) return "连续失败阈值需为 1–100 的整数";
  if (!inRange(f.cooldownSec, 1, 3600)) return "暂停恢复等待需为 1–3600 秒";
  if (!inRange(f.canaryPercent, 0, 100)) return "试用比例需为 0–100 的整数";
  if (f.canaryPercent > 0 && f.canaryBackendId == null) return "试用比例大于 0 时请选择试用后端";
  if (!inRange(f.cacheTtlSec, 1, 86400)) return "缓存有效期需为 1–86400 秒";
  if (!inRange(f.cacheMaxEntries, 1, 10000)) return "最多缓存条数需为 1–10000 的整数";
  if (!inRange(f.cacheMaxBodyBytes, 1024, 67108864)) return "单条结果最大体积需为 1024–67108864 字节";
  return null;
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
  const problem = routingProblem();
  if (problem) {
    emit("notify", problem, "err");
    return;
  }
  savingRouting.value = true;
  try {
    const saved = await api.saveRouting({ ...routingForm });
    commitRouting(saved);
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
    emit("notify", `已更新后端「${backend.name}」`, "ok");
    emit("refresh");
  } catch (err) {
    emit("notify", `更新后端失败：${err instanceof Error ? err.message : "未知错误"}`, "err");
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

async function probeCapabilities(backend: BackendView) {
  probingId.value = backend.id;
  try {
    const res = await api.probeBackendCapabilities(backend.id);
    if (res.ok) {
      const caps = res.capabilities;
      emit(
        "notify",
        `${backend.name} 能力探测成功：${caps?.targets.length ?? 0} 种格式 / ${caps?.features.length ?? 0} 项特性`,
        "ok",
      );
    } else {
      emit("notify", `${backend.name} 能力探测失败：${res.error ?? "未知错误"}`, "err");
    }
    emit("refresh");
  } catch (err) {
    emit("notify", `能力探测失败：${err instanceof Error ? err.message : "未知错误"}`, "err");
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

async function probeAll() {
  if (actionKey.value || backends.value.length === 0) return;
  actionKey.value = "all:probe";
  try {
    const results = await Promise.all(
      backends.value.map(async (backend) => {
        try {
          const res = await api.probeBackend(backend.id);
          return { backend, ok: res.ok === true, error: res.error };
        } catch (err) {
          return { backend, ok: false, error: err instanceof Error ? err.message : "未知错误" };
        }
      }),
    );
    const failed = results.filter((item) => !item.ok);
    if (failed.length === 0) {
      emit("notify", `全部 ${results.length} 个后端连接正常`, "ok");
    } else {
      const names = failed.slice(0, 2).map((item) => item.backend.name).join("、");
      emit(
        "notify",
        `测试完成：${results.length - failed.length} 正常，${failed.length} 异常（${names}${failed.length > 2 ? " 等" : ""}）`,
        "err",
      );
    }
    emit("refresh");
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
      emit("notify", `全部后端${label}成功（${okCount}/${res.results.length}）`, "ok");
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

const converterInstances = ref<ConverterInstanceView[]>([]);
const loadingConverters = ref(false);
const convertersError = ref("");

const ADD_MODE_OPTIONS = [
  { value: "converter", label: "关联已部署转换器" },
  { value: "manual", label: "手动填写外部后端" },
];

const modal = reactive({
  open: false,
  mode: "create" as "create" | "edit",
  id: null as number | null,
  addMode: "converter" as "converter" | "manual",
  converterId: null as number | null,
  bindWeight: 100,
  bindEnabled: true,
  bindDrain: false,
  bindTimeoutMs: 0,
  bindTags: "",
  binding: false,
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
  engine: "subconverter",
  capTargets: "",
  capFeatures: "",
  capSource: "manual",
  capVerified: false,
  isManaged: false,
  submitting: false,
  error: "",
});

const converterOptions = computed(() =>
  converterInstances.value.map((inst) => {
    const linked = inst.backendId != null && backends.value.some((b) => b.id === inst.backendId);
    const status =
      inst.status === "running" ? "运行中" : inst.status === "stopped" ? "已停止" : inst.status;
    const engine = inst.engine === "adapter" ? "adapter" : inst.engine || "subconverter";
    return {
      value: String(inst.id),
      label: `${inst.name} · ${engine} · ${status}${linked ? " · 已关联后端" : ""}`,
    };
  }),
);

const selectedConverter = computed(
  () => converterInstances.value.find((inst) => inst.id === modal.converterId) ?? null,
);
const selectedConverterLinkedBackend = computed(() => {
  const inst = selectedConverter.value;
  if (!inst?.backendId) return null;
  return backends.value.find((b) => b.id === inst.backendId) ?? null;
});

function converterCapabilitySummary(inst: ConverterInstanceView): string {
  const caps = inst.capabilities;
  if (!caps || (caps.targets.length === 0 && caps.features.length === 0)) return "未配置能力（通配）";
  const brief = (items: string[]) =>
    items.slice(0, 3).join(" / ") + (items.length > 3 ? " +" + (items.length - 3) : "");
  const parts: string[] = [];
  if (caps.targets.length > 0) parts.push(brief(caps.targets));
  if (caps.features.length > 0) parts.push("特性 " + brief(caps.features));
  return parts.join(" · ");
}

async function loadConverters() {
  loadingConverters.value = true;
  convertersError.value = "";
  try {
    const res = await api.converters();
    converterInstances.value = res.items;
    const stillExists =
      modal.converterId != null && res.items.some((inst) => inst.id === modal.converterId);
    if (!stillExists) {
      const firstUnlinked = res.items.find(
        (inst) => inst.backendId == null || !backends.value.some((b) => b.id === inst.backendId),
      );
      modal.converterId = (firstUnlinked ?? res.items[0])?.id ?? null;
    }
  } catch (err) {
    convertersError.value = err instanceof Error ? err.message : "读取转换器实例失败";
    converterInstances.value = [];
    modal.converterId = null;
  } finally {
    loadingConverters.value = false;
  }
}

function selectConverter(value: string) {
  const id = Number(value);
  modal.converterId = Number.isInteger(id) && id > 0 ? id : null;
  modal.error = "";
}

function goManageConverters() {
  modal.open = false;
  emit("manageConverters");
}

function editLinkedConverterBackend() {
  const backend = selectedConverterLinkedBackend.value;
  if (backend) openEdit(backend);
}

function openCreate() {
  Object.assign(modal, {
    open: true,
    mode: "create",
    id: null,
    addMode: "converter",
    converterId: null,
    bindWeight: 100,
    bindEnabled: true,
    bindDrain: false,
    bindTimeoutMs: 0,
    bindTags: "",
    binding: false,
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
    engine: "subconverter",
    capTargets: "",
    capFeatures: "",
    capSource: "manual",
    capVerified: false,
    isManaged: false,
    submitting: false,
    error: "",
  });
  void loadConverters();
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
    engine: backend.engine || "subconverter",
    capTargets: (backend.capabilities?.targets ?? []).join(", "),
    capFeatures: (backend.capabilities?.features ?? []).join(", "),
    capSource: backend.capabilities?.source || "manual",
    capVerified: backend.capabilities?.verified === true,
    isManaged: backend.source === "managed",
    submitting: false,
    error: "",
  });
}

async function submitModal() {
  if (!modal.name.trim()) {
    modal.error = "请输入后端名称";
    return;
  }
  if (!modal.isManaged && !modal.url.trim()) {
    modal.error = "请输入后端地址";
    return;
  }
  modal.submitting = true;
  modal.error = "";
  try {
    const weight = Math.min(100, Math.max(1, Math.round(Number(modal.weight) || 1)));
    const timeoutMs = Math.min(120000, Math.max(0, Math.round(Number(modal.timeoutMs) || 0)));
    const payload: BackendUpsert = {
      name: modal.name.trim(),
      weight,
      enabled: modal.enabled,
      drain: modal.drain,
      timeoutMs,
      tags: modal.tags.trim(),
    };
    if (!modal.isManaged) {
      payload.url = modal.url.trim();
      payload.engine = modal.engine;
      payload.capabilities = {
        targets: modal.capTargets
          .split(/[,\s，]+/)
          .map((item) => item.trim())
          .filter(Boolean),
        features: modal.capFeatures
          .split(/[,\s，]+/)
          .map((item) => item.trim())
          .filter(Boolean),
        verified: modal.capVerified,
        source: modal.capSource || "manual",
      };
      if (modal.mode === "create") {
        if (modal.token.trim()) payload.token = modal.token.trim();
      } else if (modal.clearToken) {
        payload.token = "";
      } else if (modal.token.trim()) {
        payload.token = modal.token.trim();
      }
    }
    if (modal.mode === "create") {
      await api.createBackend(payload);
      emit("notify", `已添加后端：${payload.name}`, "ok");
    } else if (modal.id !== null) {
      await api.updateBackend(modal.id, payload);
      emit("notify", `已更新后端：${payload.name}`, "ok");
    }
    modal.open = false;
    emit("refresh");
  } catch (err) {
    modal.error = err instanceof Error ? err.message : "保存失败";
  } finally {
    modal.submitting = false;
  }
}

async function submitConverterBind() {
  if (modal.binding) return;
  const inst = selectedConverter.value;
  if (!inst) {
    modal.error = "请选择已部署的转换器实例";
    return;
  }
  if (selectedConverterLinkedBackend.value) {
    modal.error = "该转换器已关联托管后端，请直接编辑该后端";
    return;
  }
  modal.binding = true;
  modal.error = "";
  try {
    const weight = Math.min(100, Math.max(1, Math.round(Number(modal.bindWeight) || 100)));
    const timeoutMs = Math.min(120000, Math.max(0, Math.round(Number(modal.bindTimeoutMs) || 0)));
    const res = await api.bindConverterBackend(inst.id, {
      weight,
      enabled: modal.bindEnabled,
      drain: modal.bindDrain,
      timeoutMs,
      tags: modal.bindTags.trim(),
    });
    modal.open = false;
    emit("notify", res.message || `已关联转换器：${inst.name}`, "ok");
    await loadConverters();
    emit("refresh");
  } catch (err) {
    modal.error = err instanceof Error ? err.message : "关联转换器失败";
  } finally {
    modal.binding = false;
  }
}

function submitBackendForm() {
  if (modal.mode === "create" && modal.addMode === "converter") {
    void submitConverterBind();
  } else {
    void submitModal();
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
    emit("notify", `已删除后端：${target.name}`, "ok");
    emit("refresh");
  } catch (err) {
    emit("notify", `删除失败：${err instanceof Error ? err.message : "未知错误"}`, "err");
  } finally {
    deleting.value = false;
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
      hint="保存后立即生效 · 可按 Ctrl/⌘ + S 快速保存"
      save-label="保存分配设置"
      @save="saveRouting"
      @reset="resetRouting"
    />

    <div class="st-backends-top">
      <section class="st-card st-stats-card" aria-label="后端池概览指标">
      <div class="st-stats-grid">
        <div class="st-stat-cell">
          <p class="st-stat-label">在线后端</p>
          <p class="st-stat-value">
            {{ summary?.healthy ?? 0 }}
            <span class="st-stat-value__unit">/ {{ summary?.enabled ?? 0 }}</span>
          </p>
          <p class="st-stat-meta">共 {{ summary?.total ?? 0 }} 个后端</p>
        </div>
        <div class="st-stat-cell">
          <p class="st-stat-label">分配方式</p>
          <p class="st-stat-value st-stat-value--compact">{{ strategyShortLabel }}</p>
          <p class="st-stat-meta">
            最多尝试 {{ routingForm.maxAttempts }} 次 · 总超时 {{ timeoutSummary }}
          </p>
        </div>
        <div class="st-stat-cell">
          <p class="st-stat-label">暂停后端</p>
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
      <div class="st-backends-actions">
        <UiButton :disabled="loading" @click="emit('refresh')" variant="quiet" size="sm">
          <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': loading }" />
          刷新
        </UiButton>
        <UiButton
          :disabled="actionKey !== null || backends.length === 0"
          @click="probeAll"
          variant="quiet"
          size="sm"
          title="逐个测试全部后端的连接状态"
        >
          <Play class="h-3.5 w-3.5" :class="{ 'animate-pulse': actionKey === 'all:probe' }" />
          {{ actionKey === "all:probe" ? "测试中" : "全部测试" }}
        </UiButton>
        <UiButton
          :disabled="actionKey !== null"
          @click="runAllAction('readconf', '重新加载配置')"
          variant="quiet"
          size="sm"
          title="全部后端重新加载配置"
        >
          <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': actionKey === 'all:readconf' }" />
          全部重载
        </UiButton>
        <UiButton
          :disabled="actionKey !== null"
          @click="runAllAction('flushcache', '清除缓存')"
          variant="quiet"
          size="sm"
          title="全部后端清除转换缓存"
        >
          <Eraser class="h-3.5 w-3.5" />
          清除缓存
        </UiButton>
        <UiButton @click="openCreate" variant="primary" size="sm">
          <Plus class="h-3.5 w-3.5" />
          添加后端
        </UiButton>
      </div>
    </div>

    <!-- Routing & cache -->
    <section class="st-card p-4">
      <div class="flex flex-wrap items-center justify-between gap-3">
        <div class="st-card-head-main">
          <span class="st-head-icon st-head-icon--blue"><SlidersHorizontal class="h-3.5 w-3.5" /></span>
          <h3 class="st-section-title">分配与缓存设置</h3>
          <span v-if="routingDirty" class="st-pill st-pill--warn">未保存</span>
        </div>
        <div class="flex flex-wrap items-center gap-2">
          <UiButton @click="purgeCache" variant="quiet" size="sm" title="仅清除网关内存中的转换结果缓存">
            <Eraser class="h-3.5 w-3.5" />
            清空结果缓存
          </UiButton>
          <UiButton @click="showRouting = !showRouting" variant="quiet" size="sm">
            {{ showRouting ? "收起设置" : "展开设置" }}
            <ChevronUp v-if="showRouting" class="h-3.5 w-3.5" />
            <ChevronDown v-else class="h-3.5 w-3.5" />
          </UiButton>
        </div>
      </div>

      <div
        v-if="cacheStats && (routingForm.cacheEnabled || cacheStats.entries > 0)"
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
        <div class="flex flex-wrap items-center justify-between gap-3 rounded-field border border-line bg-soft px-3 py-2.5">
          <div class="flex items-center gap-2.5">
            <UiSwitch v-model="routingForm.capabilityFilterEnabled" label="启用能力与规则过滤" />
            <div>
              <div class="text-[0.82rem] font-medium text-ink">启用能力过滤与自定义路由规则</div>
              <p class="st-hint !mt-0">
                {{ (routingForm.rules ?? []).length }} 条规则 · 在左侧「路由规则」菜单编辑
              </p>
            </div>
          </div>
          <UiButton variant="quiet" size="sm" @click="emit('openRouting')">
            编辑路由规则
          </UiButton>
        </div>
        <div class="grid grid-cols-1 gap-4 sm:grid-cols-2 lg:grid-cols-3">
          <div>
            <label class="st-label">分配方式</label>
            <UiSelect v-model="routingForm.strategy" :options="STRATEGY_OPTIONS" aria-label="分配方式" />
            <p class="st-hint">权重越高，分到的请求越多</p>
          </div>
          <div>
            <label class="st-label">固定依据（固定后端时生效）</label>
            <UiSelect v-model="routingForm.stickyKey" :options="STICKY_KEY_OPTIONS" aria-label="固定依据" />
            <p class="st-hint">同一来源固定使用同一后端</p>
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
              max="600000"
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
            <label class="st-label">试用后端</label>
            <UiSelect v-model="canaryValue" :options="canaryOptions" aria-label="试用后端" />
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
            <p class="st-hint">按订阅 ID 分配，比例内的订阅优先使用该后端</p>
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
      <div v-for="b in backends" :key="b.id" class="st-card st-backend-card flex flex-col p-4">
        <div class="flex items-start justify-between gap-3">
          <div class="flex min-w-0 items-center gap-2.5">
            <span class="st-head-icon st-head-icon--teal"><Server class="h-3.5 w-3.5" /></span>
            <div class="min-w-0">
              <h3 class="truncate font-display text-[0.98rem] font-semibold text-ink">
                {{ b.name }}
              </h3>
              <p class="mono mt-0.5 truncate text-[11px] text-ink-3" :title="b.url">{{ b.url }}</p>
            </div>
          </div>
          <span class="st-pill st-pill--dot shrink-0" :class="statusMeta(b).className">
            {{ statusMeta(b).label }}
          </span>
        </div>
        <div class="mt-2 flex flex-wrap items-center gap-1.5">
          <span class="st-pill">{{ b.engine === "adapter" ? "adapter 协议" : (b.engine || "subconverter") }}</span>
          <span v-if="b.source === 'managed'" class="st-pill st-pill--accent">托管后端</span>
          <span v-if="displayTags(b)" class="st-pill">{{ displayTags(b) }}</span>
        </div>

        <p class="mt-2.5 flex items-center gap-1.5 rounded-field bg-soft px-2.5 py-1.5 text-[11px] text-ink-2">
          <span class="min-w-0 flex-1 truncate" :title="capabilityTitle(b)">{{ capabilityLine(b) }}</span>
          <span v-if="b.capabilities && b.capabilities.verified && (b.capabilities.targets.length > 0 || b.capabilities.features.length > 0)" class="shrink-0 text-ok">已验证</span>
        </p>

        <div class="st-backend-stats mt-3 grid grid-cols-4 gap-2 p-2.5 text-center">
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
          <div title="其他后端失败后，改由本后端处理的次数">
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
              :label="b.enabled ? '停用后端' : '启用后端'"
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
          class="mt-3 line-clamp-2 rounded-field bg-danger-soft px-3 py-2 text-[11px] leading-relaxed break-all text-danger"
          :title="b.lastError"
        >
          最近错误：{{ friendlyBackendError(b.lastError) }}
        </p>

        <div class="mt-auto flex flex-wrap items-center gap-1.5 pt-4">
          <UiButton :disabled="probingId === b.id" @click="probe(b)" variant="quiet" size="sm" class="h-8 px-2.5">
            <Play class="h-3 w-3" />
            {{ probingId === b.id ? "测试中" : "测试连接" }}
          </UiButton>
          <UiButton
            v-if="b.source !== 'managed'"
            :disabled="probingId === b.id"
            @click="probeCapabilities(b)"
            variant="quiet"
            size="sm"
            class="h-8 px-2.5"
          >
            {{ probingId === b.id ? "探测中" : "探测能力" }}
          </UiButton>
          <UiButton :disabled="actionKey !== null" @click="runAction(b, 'readconf', '重新加载配置')" variant="ghost" size="sm" class="h-8 px-2.5">
            {{ actionKey === `${b.id}:readconf` ? "执行中" : "重新加载配置" }}
          </UiButton>
          <UiButton :disabled="actionKey !== null" @click="runAction(b, 'refreshrules', '刷新规则')" variant="ghost" size="sm" class="h-8 px-2.5">
            {{ actionKey === `${b.id}:refreshrules` ? "执行中" : "刷新规则" }}
          </UiButton>
          <UiButton :disabled="actionKey !== null" @click="runAction(b, 'flushcache', '清除缓存')" variant="ghost" size="sm" class="h-8 px-2.5">
            {{ actionKey === `${b.id}:flushcache` ? "执行中" : "清除缓存" }}
          </UiButton>
          <span class="ml-auto flex items-center gap-0.5">
            <button
              type="button"
              class="st-icon-btn h-8 w-8"
              title="编辑后端"
              aria-label="编辑后端"
              @click="openEdit(b)"
            >
              <Pencil class="h-3.5 w-3.5" />
            </button>
            <button
              type="button"
              class="st-icon-btn st-icon-btn--danger h-8 w-8"
              title="删除后端"
              aria-label="删除后端"
              @click="pendingDelete = b"
            >
              <Trash2 class="h-3.5 w-3.5" />
            </button>
          </span>
        </div>
      </div>
    </div>
    <div v-else class="st-card"><EmptyState :icon="Server" title="尚未配置后端" /></div>

    <!-- Add/Edit modal -->
    <UiDialog
      :open="modal.open"
      :title="modal.mode === 'create' ? '添加后端' : `编辑后端 · ${modal.name}`"
      :subtitle="modal.mode === 'create' && modal.addMode === 'converter' ? '自动关联已部署转换器并带出地址、Token 与能力画像' : '保存后立即生效'"
      size="md"
      @update:open="(value) => !value && (modal.open = false)"
    >
      <form id="backend-modal-form" class="space-y-4" @submit.prevent="submitBackendForm">
        <div v-if="modal.mode === 'create'">
          <label class="st-label">添加方式</label>
          <UiSegmented v-model="modal.addMode" :options="ADD_MODE_OPTIONS" aria-label="添加方式" />
        </div>

        <template v-if="modal.mode === 'create' && modal.addMode === 'converter'">
          <div class="space-y-4">
            <div
              v-if="loadingConverters && converterInstances.length === 0"
              class="flex items-center gap-2 rounded-card border border-line bg-soft px-3 py-4 text-xs text-ink-3"
            >
              <span class="st-spinner" />
              正在读取已部署转换器...
            </div>
            <div
              v-else-if="converterOptions.length === 0"
              class="rounded-card border border-line bg-soft p-4 text-center"
            >
              <p class="text-xs font-medium text-ink">尚未部署转换器</p>
              <p class="st-hint !mt-1">
                在「转换器」页部署 subconverter 或 Adapter 后会自动登记为托管后端，也可直接回到这里关联。
              </p>
              <UiButton class="mt-3" variant="quiet" size="sm" @click="goManageConverters">
                <Server class="h-3.5 w-3.5" />
                前往转换器页安装
              </UiButton>
            </div>
            <template v-else>
              <div>
                <div class="flex items-center justify-between gap-2">
                  <label class="st-label">选择已部署转换器</label>
                  <button
                    type="button"
                    class="inline-flex items-center gap-1 text-[11px] text-ink-3 transition-colors hover:text-ink disabled:opacity-50"
                    :disabled="loadingConverters"
                    @click="loadConverters"
                  >
                    <RefreshCw class="h-3 w-3" :class="{ 'animate-spin': loadingConverters }" />
                    刷新实例
                  </button>
                </div>
                <UiSelect
                  :model-value="modal.converterId !== null ? String(modal.converterId) : ''"
                  :options="converterOptions"
                  placeholder="选择转换器实例"
                  aria-label="选择已部署转换器"
                  @update:model-value="selectConverter"
                />
                <p class="st-hint">自动复用实例的运行地址、访问 Token、协议引擎与能力画像，无需手动填写。</p>
                <p v-if="convertersError" class="st-hint text-warn">{{ convertersError }}</p>
              </div>

              <div v-if="selectedConverter" class="rounded-card border border-line bg-soft p-3">
                <div class="flex flex-wrap items-center gap-1.5">
                  <span class="font-medium text-ink">{{ selectedConverter.name }}</span>
                  <span class="st-pill">{{ selectedConverter.engine === "adapter" ? "adapter 协议" : (selectedConverter.engine || "subconverter") }}</span>
                  <span class="st-pill">{{ selectedConverter.driver === "docker" ? "Docker 容器" : "受管进程" }}</span>
                  <span
                    class="st-pill"
                    :class="selectedConverter.status === 'running' ? 'st-pill--ok' : 'st-pill--warn'"
                  >
                    {{ selectedConverter.status === "running" ? "运行中" : selectedConverter.status === "stopped" ? "已停止" : selectedConverter.status }}
                  </span>
                  <span v-if="selectedConverterLinkedBackend" class="st-pill st-pill--accent">
                    托管后端 #{{ selectedConverterLinkedBackend.id }}
                  </span>
                  <span v-else class="st-pill st-pill--warn">尚未登记后端</span>
                </div>
                <p class="mono mt-1.5 truncate text-[11px] text-ink-3" :title="selectedConverter.url">
                  {{ selectedConverter.url || "实例启动后自动生成地址" }}
                </p>
                <p class="mt-1 text-[11px] text-ink-2">
                  能力画像：{{ converterCapabilitySummary(selectedConverter) }}
                </p>
              </div>

              <template v-if="selectedConverter">
                <template v-if="selectedConverterLinkedBackend">
                  <div class="rounded-field bg-ok-soft px-3 py-2 text-[11px] leading-relaxed text-ok">
                    该转换器的地址、Token、引擎与能力画像已由实例自动同步到托管后端，无需重复添加。点击下方“编辑该托管后端”可调整权重、启停、超时与标签；实例更新或重建后能力会自动保持同步。
                  </div>
                  <div class="flex flex-wrap items-center gap-2">
                    <UiButton variant="quiet" size="sm" @click="goManageConverters">管理转换器实例</UiButton>
                    <span class="st-hint !mt-0">切换手动模式可添加其他外部后端。</span>
                  </div>
                </template>
                <template v-else>
                  <div class="rounded-field bg-warn-soft px-3 py-2 text-[11px] leading-relaxed text-warn">
                    {{
                      selectedConverter.status === "running"
                        ? "保存时会自动使用该实例当前运行地址、Token、引擎与能力画像创建托管后端，无需手动填写。"
                        : "该实例当前未运行。请先在「转换器」页启动实例，再回来关联为托管后端。"
                    }}
                  </div>
                  <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
                    <div>
                      <label class="st-label">权重（1–100）</label>
                      <input v-model.number="modal.bindWeight" type="number" min="1" max="100" class="field mono" />
                      <p class="st-hint">默认 100；数值越大分到的请求越多</p>
                    </div>
                    <div>
                      <label class="st-label">单独设置超时（毫秒，0 使用全局）</label>
                      <input v-model.number="modal.bindTimeoutMs" type="number" min="0" max="120000" class="field mono" />
                    </div>
                    <div class="sm:col-span-2">
                      <label class="st-label">标签（可选）</label>
                      <input v-model="modal.bindTags" type="text" placeholder="例如 东京 / 高配 / 备用" class="field" />
                      <p class="st-hint">自定义标签会保留；managed 与引擎标记由系统自动维护。</p>
                    </div>
                  </div>
                  <div class="flex flex-wrap items-center gap-6 border-t border-line pt-4">
                    <label class="flex items-center gap-2.5 text-xs text-ink-2">
                      <UiSwitch v-model="modal.bindEnabled" label="启用后端" />
                      启用
                    </label>
                    <label class="flex items-center gap-2.5 text-xs text-ink-2">
                      <UiSwitch v-model="modal.bindDrain" :disabled="!modal.bindEnabled" label="暂停接新请求" />
                      暂停接新请求（不参与分流）
                    </label>
                  </div>
                </template>
              </template>
            </template>
          </div>
        </template>

        <template v-else>
          <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
          <div>
            <label class="st-label">后端名称</label>
            <input v-model="modal.name" type="text" placeholder="例如 主力-东京" class="field" :disabled="modal.isManaged" />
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
              :disabled="modal.isManaged"
              placeholder="http://127.0.0.1:25500"
              class="field mono"
            />
            <p v-if="modal.isManaged" class="st-hint">
              托管后端的地址、Token、引擎与能力画像由转换器实例自动维护，这里只需调整权重、启停、超时与标签。
            </p>
            <UiButton
              v-if="modal.isManaged"
              type="button"
              variant="quiet"
              size="sm"
              class="mt-2 h-7 px-2.5"
              @click="goManageConverters"
            >
              前往转换器页管理实例
            </UiButton>
          </div>
          <div class="sm:col-span-2">
            <label class="st-label">
              访问 Token（可选）
            </label>
            <input
              v-model="modal.token"
              type="password"
              autocomplete="new-password"
              :disabled="modal.clearToken || modal.isManaged"
              :placeholder="
                modal.mode === 'edit' && modal.hasToken && !modal.clearToken
                  ? '留空则保持现有 Token 不变'
                  : '填写后端的 api_access_token，没有可留空'
              "
              class="field mono"
            />
            <div v-if="modal.mode === 'edit' && modal.hasToken" class="mt-2 flex items-center justify-between gap-2">
              <p class="st-hint !mt-0">Token 仅保存在服务端，不会明文显示</p>
              <UiButton @click="modal.clearToken = !modal.clearToken" variant="ghost" size="sm" class="h-7 px-2 text-[0.72rem]">
                {{ modal.clearToken ? "取消清除" : "清除已保存 Token" }}
              </UiButton>
            </div>
          </div>
          <div>
            <label class="st-label">协议引擎</label>
            <UiSelect
              v-model="modal.engine"
              :disabled="modal.isManaged"
              :options="[
                { value: 'subconverter', label: 'subconverter（HTTP 兼容接口）' },
                { value: 'adapter', label: 'adapter（自定义适配器协议）' },
              ]"
              aria-label="协议引擎"
            />
            <p class="st-hint">
              {{ modal.isManaged ? "协议引擎由转换器实例自动提供" : "adapter 使用 /convert 协议，可通过「探测能力」自动获取画像" }}
            </p>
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
          <div class="sm:col-span-2">
            <label class="st-label">能力画像 · 支持的目标格式 targets（逗号分隔）</label>
            <input
              v-model="modal.capTargets"
              type="text"
              :disabled="modal.isManaged"
              placeholder="例如 clash, sing-box, surge, v2ray"
              class="field mono"
            />
          </div>
          <div class="sm:col-span-2">
            <label class="st-label">能力画像 · 支持的查询特性 features（逗号分隔）</label>
            <input
              v-model="modal.capFeatures"
              type="text"
              :disabled="modal.isManaged"
              placeholder="例如 rename, filters, emoji, script"
              class="field mono"
            />
            <p class="st-hint">
              留空表示通配；严格规则默认排除未配置后端。来源：{{ modal.capSource }}
            </p>
          </div>
        </div>

        <div class="flex flex-wrap items-center gap-6 border-t border-line pt-4">
          <label class="flex items-center gap-2.5 text-xs text-ink-2">
            <UiSwitch v-model="modal.enabled" label="启用后端" />
            启用
          </label>
          <label class="flex items-center gap-2.5 text-xs text-ink-2">
            <UiSwitch v-model="modal.drain" :disabled="!modal.enabled" label="暂停接新请求" />
            暂停接新请求（不参与分流，保留后端配置）
          </label>
        </div>
        </template>

        <p v-if="modal.error" class="rounded-field bg-danger-soft px-3 py-2 text-xs font-medium text-danger">
          {{ modal.error }}
        </p>

      </form>
      <template #footer>
        <UiButton
          variant="quiet"
          size="sm"
          :disabled="modal.submitting || modal.binding"
          @click="modal.open = false"
        >
          取消
        </UiButton>
        <template v-if="modal.mode === 'create' && modal.addMode === 'converter'">
          <UiButton
            v-if="selectedConverterLinkedBackend"
            variant="primary"
            size="sm"
            @click="editLinkedConverterBackend"
          >
            <Pencil class="h-3.5 w-3.5" />
            编辑该托管后端
          </UiButton>
          <UiButton
            v-else-if="converterOptions.length > 0"
            type="submit"
            form="backend-modal-form"
            variant="primary"
            size="sm"
            :loading="modal.binding"
            :disabled="!selectedConverter || selectedConverter.status !== 'running'"
          >
            <Plus v-if="!modal.binding" class="h-3.5 w-3.5" />
            {{ modal.binding ? "关联中..." : "关联为后端" }}
          </UiButton>
        </template>
        <UiButton
          v-else
          type="submit"
          form="backend-modal-form"
          variant="primary"
          size="sm"
          :loading="modal.submitting"
        >
          <Save v-if="!modal.submitting" class="h-3.5 w-3.5" />
          {{ modal.submitting ? "保存中..." : modal.mode === "create" ? "添加后端" : "保存修改" }}
        </UiButton>
      </template>
    </UiDialog>

    <ConfirmDialog
      :open="pendingDelete !== null"
      title="删除后端"
      :message="pendingDelete ? `确认删除后端「${pendingDelete.name}」（${pendingDelete.url}）吗？删除后会立即从后端列表中移除。` : ''"
      confirm-label="删除后端"
      :loading="deleting"
      @update:open="(value) => !value && (pendingDelete = null)"
      @confirm="confirmDelete"
    />
  </div>
</template>
