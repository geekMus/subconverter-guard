<script setup lang="ts">
import type {
  BackendAction,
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
import { computed, nextTick, onBeforeUnmount, reactive, ref, watch } from "vue";
import { api } from "../api";
import { useDraft } from "../composables/useDraft";
import { formatLatencyMs, formatTime, routingStrategyLabel } from "../format";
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
  cacheStats?: CacheStats | null;
  loading?: boolean;
}>();

const emit = defineEmits<{
  refresh: [];
  notify: [msg: string, tone?: "ok" | "err"];
  dirtyChange: [dirty: boolean, count: number];
  manageConverters: [];
}>();

const STRATEGY_OPTIONS = [
  { value: "weighted_rr", label: "按权重轮询（推荐）" },
  { value: "least_latency", label: "优先最快后端" },
  { value: "sticky", label: "固定后端" },
];
const STICKY_KEY_OPTIONS = [
  { value: "sub_id", label: "订阅 ID" },
  { value: "url", label: "订阅地址" },
  { value: "ip", label: "客户端 IP" },
];
const showRouting = ref(false);
const savingRouting = ref(false);
const cacheStats = ref<CacheStats | null>(null);
watch(
  () => props.cacheStats,
  (value) => {
    if (value) cacheStats.value = value;
  },
  { immediate: true },
);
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

const strategyShortLabel = computed(() => routingStrategyLabel(routingForm.strategy));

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
  if (b.drain) return { label: "已暂停接新请求", className: "st-pill--warn" };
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

function displayTags(b: BackendView): string {
  const skip = new Set(["managed", "subconverter", "subgate"]);
  return b.tags
    .split(/[,\s，]+/)
    .map((tag) => tag.trim())
    .filter((tag) => tag && !skip.has(tag.toLowerCase()))
    .join(", ");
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

const routingErrors = reactive<Record<string, string>>({});
const routingError = ref("");
const ROUTING_FIELDS = [
  "maxAttempts",
  "attemptTimeoutMs",
  "totalTimeoutMs",
  "probeIntervalSec",
  "failureThreshold",
  "cooldownSec",
  "canaryPercent",
  "canaryBackendId",
  "cacheTtlSec",
  "cacheMaxEntries",
  "cacheMaxBodyBytes",
] as const;

function clearRoutingErrors() {
  for (const key of Object.keys(routingErrors)) delete routingErrors[key];
}

async function focusRoutingError() {
  await nextTick();
  const form = document.getElementById("routing-form");
  const target = form?.querySelector<HTMLElement>(".st-field-invalid, .st-field-error");
  if (!target) return;
  target.scrollIntoView({ block: "center", behavior: "smooth" });
  const focusable = target.matches("input, textarea, button")
    ? target
    : target.querySelector<HTMLElement>("input:not([type='hidden']), textarea, button");
  focusable?.focus({ preventScroll: true });
}

for (const key of ROUTING_FIELDS) {
  watch(
    () => routingForm[key],
    () => {
      delete routingErrors[key];
      if (key === "canaryPercent") delete routingErrors.canaryBackendId;
      routingError.value = "";
    },
  );
}
watch(
  () => routingForm.cacheEnabled,
  (enabled) => {
    if (!enabled) {
      delete routingErrors.cacheTtlSec;
      delete routingErrors.cacheMaxEntries;
      delete routingErrors.cacheMaxBodyBytes;
    }
    routingError.value = "";
  },
);

function collectRoutingErrors(): Record<string, string> {
  const f = routingForm;
  const errors: Record<string, string> = {};
  if (!inRange(f.maxAttempts, 1, 5)) errors.maxAttempts = "最多尝试次数需为 1–5 的整数";
  if (!inRange(f.attemptTimeoutMs, 500, 120000)) {
    errors.attemptTimeoutMs = "单次请求超时需为 500–120000 毫秒";
  }
  if (!inRange(f.totalTimeoutMs, 500, 600000)) {
    errors.totalTimeoutMs = "总等待上限需为 500–600000 毫秒";
  } else if (
    !errors.attemptTimeoutMs &&
    inRange(f.attemptTimeoutMs, 500, 120000) &&
    f.totalTimeoutMs < f.attemptTimeoutMs
  ) {
    errors.totalTimeoutMs = "总等待上限不能小于单次请求超时";
  }
  if (!inRange(f.probeIntervalSec, 5, 3600)) errors.probeIntervalSec = "自动检测间隔需为 5–3600 秒";
  if (!inRange(f.failureThreshold, 1, 100)) errors.failureThreshold = "连续失败阈值需为 1–100 的整数";
  if (!inRange(f.cooldownSec, 1, 3600)) errors.cooldownSec = "暂停恢复等待需为 1–3600 秒";
  if (!inRange(f.canaryPercent, 0, 100)) {
    errors.canaryPercent = "试用比例需为 0–100 的整数";
  } else if (f.canaryPercent > 0 && f.canaryBackendId == null) {
    errors.canaryBackendId = "试用比例大于 0 时请选择试用后端";
  }
  if (f.cacheEnabled) {
    if (!inRange(f.cacheTtlSec, 1, 86400)) errors.cacheTtlSec = "缓存有效期需为 1–86400 秒";
    if (!inRange(f.cacheMaxEntries, 1, 10000)) errors.cacheMaxEntries = "最多缓存条数需为 1–10000 的整数";
    if (!inRange(f.cacheMaxBodyBytes, 1024, 67108864)) {
      errors.cacheMaxBodyBytes = "单条结果最大体积需为 1024–67108864 字节";
    }
  }
  return errors;
}

function routingServerField(message: string): string | null {
  if (/尝试次数/.test(message)) return "maxAttempts";
  if (/单次请求超时/.test(message)) return "attemptTimeoutMs";
  if (/总等待|总超时/.test(message)) return "totalTimeoutMs";
  if (/检测间隔/.test(message)) return "probeIntervalSec";
  if (/连续失败|失败阈值/.test(message)) return "failureThreshold";
  if (/暂停.*恢复|恢复等待|冷却/.test(message)) return "cooldownSec";
  if (/试用后端/.test(message)) return "canaryBackendId";
  if (/试用比例/.test(message)) return "canaryPercent";
  if (/缓存有效期/.test(message)) return "cacheTtlSec";
  if (/缓存条数/.test(message)) return "cacheMaxEntries";
  if (/结果.*体积|最大体积/.test(message)) return "cacheMaxBodyBytes";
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
  const errors = collectRoutingErrors();
  clearRoutingErrors();
  Object.assign(routingErrors, errors);
  routingError.value = "";
  if (Object.keys(errors).length > 0) {
    await focusRoutingError();
    return;
  }
  savingRouting.value = true;
  try {
    const payload: RoutingSettings = {
      ...routingForm,
      cacheTtlSec: inRange(routingForm.cacheTtlSec, 1, 86400)
        ? routingForm.cacheTtlSec
        : DEFAULT_ROUTING.cacheTtlSec,
      cacheMaxEntries: inRange(routingForm.cacheMaxEntries, 1, 10000)
        ? routingForm.cacheMaxEntries
        : DEFAULT_ROUTING.cacheMaxEntries,
      cacheMaxBodyBytes: inRange(routingForm.cacheMaxBodyBytes, 1024, 67108864)
        ? routingForm.cacheMaxBodyBytes
        : DEFAULT_ROUTING.cacheMaxBodyBytes,
    };
    const saved = await api.saveRouting(payload);
    commitRouting(saved);
    emit("notify", "分配与缓存设置已保存并生效", "ok");
    emit("refresh");
    await loadCacheStats();
  } catch (err) {
    const message = err instanceof Error ? err.message : "未知错误";
    const field = routingServerField(message);
    if (field) {
      clearRoutingErrors();
      routingErrors[field] = message;
      await focusRoutingError();
    } else {
      routingError.value = message;
      await nextTick();
      document.getElementById("routing-form")?.scrollIntoView({ block: "start", behavior: "smooth" });
    }
  } finally {
    savingRouting.value = false;
  }
}

function resetRouting() {
  if (savingRouting.value || !routingDirty.value) return;
  resetRoutingForm();
  clearRoutingErrors();
  routingError.value = "";
  emit("notify", "已放弃未保存的分配与缓存修改", "ok");
}

async function purgeCache() {
  try {
    const res = await api.purgeCache();
    emit("notify", `已清空结果缓存 ${res.purged} 条`, "ok");
    await loadCacheStats();
  } catch (err) {
    emit("notify", `清空结果缓存失败：${err instanceof Error ? err.message : "未知错误"}`, "err");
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
    emit("notify", `连接检测失败：${err instanceof Error ? err.message : "未知错误"}`, "err");
  } finally {
    probingId.value = null;
  }
}

async function runAction(backend: BackendView, action: BackendAction, label: string) {
  actionKey.value = `${backend.id}:${action}`;
  try {
    const res = await api.backendActionOne(backend.id, action);
    if (res.ok) {
      emit("notify", `${backend.name} · ${label}成功：${res.body || "已完成"}`, "ok");
    } else {
      emit("notify", `${backend.name} · ${label}失败（状态码 ${res.status}）：${res.body}`, "err");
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
        `检测完成：${results.length - failed.length} 正常，${failed.length} 异常（${names}${failed.length > 2 ? " 等" : ""}）`,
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
      emit("notify", `全部后端「${label}」完成（${okCount}/${res.results.length}）`, "ok");
    } else {
      emit("notify", `全部后端「${label}」完成：${okCount} 成功，${failed} 失败`, "err");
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
  isManaged: false,
  submitting: false,
  error: "",
});
const modalErrors = reactive<Record<string, string>>({});

function clearModalErrors() {
  for (const key of Object.keys(modalErrors)) delete modalErrors[key];
}

async function focusModalError() {
  await nextTick();
  const form = document.getElementById("backend-modal-form");
  const target = form?.querySelector<HTMLElement>(".st-field-invalid, .st-field-error");
  if (!target) return;
  target.scrollIntoView({ block: "center", behavior: "smooth" });
  const focusable = target.matches("input, textarea, button")
    ? target
    : target.querySelector<HTMLElement>("input:not([type='hidden']), textarea, button");
  focusable?.focus({ preventScroll: true });
}

async function scrollModalTop() {
  await nextTick();
  document.getElementById("backend-modal-form")?.closest<HTMLElement>(".st-dialog-body")?.scrollTo({ top: 0, behavior: "smooth" });
}

function validateBackendUrl(raw: string): string | null {
  const value = raw.trim();
  if (!value) return "请输入后端地址";
  let parsed: URL;
  try {
    parsed = new URL(value);
  } catch {
    return "后端地址格式无效";
  }
  if (parsed.protocol !== "http:" && parsed.protocol !== "https:") return "后端地址仅支持 http / https";
  if (!parsed.hostname) return "后端地址缺少主机名";
  if (parsed.username || parsed.password) return "后端地址不能包含账号密码";
  if (parsed.search || parsed.hash) return "后端地址不能包含查询参数或片段";
  return null;
}

watch(() => modal.name, () => {
  delete modalErrors.name;
  modal.error = "";
});
watch([() => modal.url, () => modal.isManaged], () => {
  delete modalErrors.url;
  modal.error = "";
});
watch([() => modal.addMode, () => modal.converterId], () => {
  delete modalErrors.converter;
  modal.error = "";
});
watch([() => modal.weight, () => modal.timeoutMs], () => {
  delete modalErrors.weight;
  delete modalErrors.timeoutMs;
  modal.error = "";
});
watch([() => modal.bindWeight, () => modal.bindTimeoutMs], () => {
  delete modalErrors.bindWeight;
  delete modalErrors.bindTimeoutMs;
  modal.error = "";
});

const converterOptions = computed(() =>
  converterInstances.value.map((inst) => {
    const linked = inst.backendId != null && backends.value.some((b) => b.id === inst.backendId);
    const status =
      inst.status === "running" ? "运行中" : inst.status === "stopped" ? "已停止" : inst.status;
    return {
      value: String(inst.id),
      label: `${inst.name} · ${status}${linked ? " · 已关联后端" : ""}`,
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

async function loadConverters() {
  loadingConverters.value = true;
  convertersError.value = "";
  try {
    const res = await api.converters();
    const available = res.items.filter((inst) => inst.driver === "docker");
    converterInstances.value = available;
    const stillExists =
      modal.converterId != null && available.some((inst) => inst.id === modal.converterId);
    if (!stillExists) {
      const firstUnlinked = available.find(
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
  delete modalErrors.converter;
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
    isManaged: false,
    submitting: false,
    error: "",
  });
  clearModalErrors();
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
    isManaged: backend.source === "managed",
    submitting: false,
    error: "",
  });
  clearModalErrors();
}

async function submitModal() {
  const errors: Record<string, string> = {};
  if (!modal.name.trim()) errors.name = "请输入后端名称";
  if (!modal.isManaged) {
    const urlError = validateBackendUrl(modal.url);
    if (urlError) errors.url = urlError;
  }
  const weight = Number(modal.weight);
  if (!Number.isInteger(weight) || weight < 1 || weight > 100) {
    errors.weight = "权重需为 1–100 的整数";
  }
  const timeoutMs = Number(modal.timeoutMs);
  if (!Number.isInteger(timeoutMs) || timeoutMs < 0 || timeoutMs > 120000) {
    errors.timeoutMs = "请求超时需为 0–120000 毫秒";
  }
  clearModalErrors();
  Object.assign(modalErrors, errors);
  if (Object.keys(errors).length > 0) {
    modal.error = "";
    await focusModalError();
    return;
  }
  modal.submitting = true;
  modal.error = "";
  try {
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
    const message = err instanceof Error ? err.message : "保存失败";
    const field = /地址/.test(message) ? "url" : /名称/.test(message) ? "name" : null;
    if (field) {
      clearModalErrors();
      modalErrors[field] = message;
      await focusModalError();
    } else {
      modal.error = message;
      await scrollModalTop();
    }
  } finally {
    modal.submitting = false;
  }
}

async function submitConverterBind() {
  if (modal.binding) return;
  const inst = selectedConverter.value;
  if (!inst) {
    clearModalErrors();
    modalErrors.converter = "请选择已部署的转换器实例";
    await focusModalError();
    return;
  }
  if (selectedConverterLinkedBackend.value) {
    clearModalErrors();
    modalErrors.converter = "这个转换器已关联托管后端，请直接编辑对应的后端";
    await focusModalError();
    return;
  }
  const weight = Number(modal.bindWeight);
  const timeoutMs = Number(modal.bindTimeoutMs);
  const errors: Record<string, string> = {};
  if (!Number.isInteger(weight) || weight < 1 || weight > 100) {
    errors.bindWeight = "权重需为 1–100 的整数";
  }
  if (!Number.isInteger(timeoutMs) || timeoutMs < 0 || timeoutMs > 120000) {
    errors.bindTimeoutMs = "请求超时需为 0–120000 毫秒";
  }
  if (Object.keys(errors).length > 0) {
    clearModalErrors();
    Object.assign(modalErrors, errors);
    modal.error = "";
    await focusModalError();
    return;
  }
  modal.binding = true;
  modal.error = "";
  try {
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
    const message = err instanceof Error ? err.message : "关联转换器失败";
    if (/转换器|实例|后端地址|关联/.test(message)) {
      clearModalErrors();
      modalErrors.converter = message;
      await focusModalError();
    } else {
      modal.error = message;
      await scrollModalTop();
    }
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

</script>

<template>
  <div class="st-page">
    <DraftSaveBar
      v-if="routingDirty"
      :dirty="routingDirty"
      :dirty-count="routingDirtyCount"
      :saving="savingRouting"
      hint="保存后立即生效，支持 Ctrl/⌘ + S 快捷保存"
      compact-hint="保存后立即生效"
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
            最多尝试 {{ routingForm.maxAttempts }} 次，总超时 {{ timeoutSummary }}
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
            缓存 {{ routingForm.cacheEnabled ? "已开启" : "已关闭" }} · {{ cacheStats ? cacheStats.entries : "—" }} 条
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
          title="检测全部后端的连接状态"
        >
          <Play class="h-3.5 w-3.5" :class="{ 'animate-pulse': actionKey === 'all:probe' }" />
          {{ actionKey === "all:probe" ? "检测中" : "全部检测" }}
        </UiButton>
        <UiButton
          :disabled="actionKey !== null"
          @click="runAllAction('readconf', '重载配置')"
          variant="quiet"
          size="sm"
          title="重载全部后端的配置"
        >
          <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': actionKey === 'all:readconf' }" />
          全部重载
        </UiButton>
        <UiButton
          :disabled="actionKey !== null"
          @click="runAllAction('flushcache', '清除后端缓存')"
          variant="quiet"
          size="sm"
          title="清除全部后端的转换缓存"
        >
          <Eraser class="h-3.5 w-3.5" />
          清除后端缓存
        </UiButton>
        <UiButton @click="openCreate" variant="primary" size="sm">
          <Plus class="h-3.5 w-3.5" />
          添加后端
        </UiButton>
      </div>
    </div>

    <!-- Routing & cache -->
    <section class="st-card st-zone-card st-zone-card--blue p-4">
      <div class="flex flex-wrap items-center justify-between gap-3">
        <div class="st-card-head-main">
          <span class="st-head-icon st-head-icon--blue"><SlidersHorizontal class="h-3.5 w-3.5" /></span>
          <h3 class="st-section-title">分配与缓存设置</h3>
          <el-tag v-if="routingDirty" class="st-pill st-pill--warn">未保存</el-tag>
        </div>
        <div class="flex flex-wrap items-center gap-2">
          <UiButton @click="purgeCache" variant="quiet" size="sm" title="仅清空网关内存中的结果缓存">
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
        <span>缓存命中 <strong class="mono text-ok">{{ cacheStats.hits }}</strong></span>
        <span>缓存未命中 <strong class="mono text-ink">{{ cacheStats.misses }}</strong></span>
        <span>请求合并 <strong class="mono text-brand-text">{{ cacheStats.coalesced }}</strong></span>
        <span>过期缓存兜底 <strong class="mono text-warn">{{ cacheStats.staleHits }}</strong></span>
        <span>超出容量清理 <strong class="mono text-ink">{{ cacheStats.evictions }}</strong></span>
      </div>

      <form
        v-if="showRouting"
        id="routing-form"
        class="mt-5 space-y-5 border-t border-line pt-5"
        @submit.prevent="saveRouting"
      >
        <el-alert
          v-if="routingError"
          :title="'保存分配与缓存设置失败：' + routingError"
          type="error"
          :closable="false"
          show-icon
          class="st-el-alert"
        />
        <div class="grid grid-cols-1 gap-4 sm:grid-cols-2 lg:grid-cols-3">
          <div>
            <label class="st-label st-label--required">分配方式</label>
            <UiSelect v-model="routingForm.strategy" :options="STRATEGY_OPTIONS" aria-label="分配方式" />
            <p class="st-hint">权重越高，分到的请求越多</p>
          </div>
          <div>
            <label class="st-label" :class="{ 'st-label--required': routingForm.strategy === 'sticky' }">固定依据（固定后端时生效）</label>
            <UiSelect
              v-model="routingForm.stickyKey"
              :options="STICKY_KEY_OPTIONS"
              aria-label="固定依据"
              :disabled="routingForm.strategy !== 'sticky'"
            />
            <p class="st-hint">同一来源固定使用同一后端</p>
          </div>
          <div>
            <label class="st-label st-label--required">最多尝试次数</label>
            <el-input-number
              v-model="routingForm.maxAttempts"
              aria-label="最多尝试次数"
              :min="1"
              :max="5"
              class="st-el-number mono"
              :class="{ 'st-field-invalid': Boolean(routingErrors.maxAttempts) }"
              :aria-invalid="Boolean(routingErrors.maxAttempts)"
            />
            <p v-if="routingErrors.maxAttempts" class="st-field-error" role="alert">{{ routingErrors.maxAttempts }}</p>
            <p v-else class="st-hint">含首次请求，默认 2 次</p>
          </div>
          <div>
            <label class="st-label st-label--required">单次请求超时（毫秒）</label>
            <el-input-number
              v-model="routingForm.attemptTimeoutMs"
              aria-label="单次请求超时（毫秒）"
              :min="500"
              :max="120000"
              class="st-el-number mono"
              :class="{ 'st-field-invalid': Boolean(routingErrors.attemptTimeoutMs) }"
              :aria-invalid="Boolean(routingErrors.attemptTimeoutMs)"
            />
            <p v-if="routingErrors.attemptTimeoutMs" class="st-field-error" role="alert">
              {{ routingErrors.attemptTimeoutMs }}
            </p>
          </div>
          <div>
            <label class="st-label st-label--required">总等待上限（毫秒）</label>
            <el-input-number
              v-model="routingForm.totalTimeoutMs"
              aria-label="总等待上限（毫秒）"
              :min="500"
              :max="600000"
              class="st-el-number mono"
              :class="{ 'st-field-invalid': Boolean(routingErrors.totalTimeoutMs) }"
              :aria-invalid="Boolean(routingErrors.totalTimeoutMs)"
            />
            <p v-if="routingErrors.totalTimeoutMs" class="st-field-error" role="alert">
              {{ routingErrors.totalTimeoutMs }}
            </p>
            <p v-else class="st-hint">所有尝试共用该时间</p>
          </div>
          <div>
            <label class="st-label st-label--required">自动检测间隔（秒）</label>
            <el-input-number
              v-model="routingForm.probeIntervalSec"
              aria-label="自动检测间隔（秒）"
              :min="5"
              :max="3600"
              class="st-el-number mono"
              :class="{ 'st-field-invalid': Boolean(routingErrors.probeIntervalSec) }"
              :aria-invalid="Boolean(routingErrors.probeIntervalSec)"
            />
            <p v-if="routingErrors.probeIntervalSec" class="st-field-error" role="alert">
              {{ routingErrors.probeIntervalSec }}
            </p>
          </div>
          <div>
            <label class="st-label st-label--required">连续失败多少次后自动暂停</label>
            <el-input-number
              v-model="routingForm.failureThreshold"
              aria-label="连续失败多少次后自动暂停"
              :min="1"
              :max="100"
              class="st-el-number mono"
              :class="{ 'st-field-invalid': Boolean(routingErrors.failureThreshold) }"
              :aria-invalid="Boolean(routingErrors.failureThreshold)"
            />
            <p v-if="routingErrors.failureThreshold" class="st-field-error" role="alert">
              {{ routingErrors.failureThreshold }}
            </p>
          </div>
          <div>
            <label class="st-label st-label--required">暂停后等待恢复（秒）</label>
            <el-input-number
              v-model="routingForm.cooldownSec"
              aria-label="暂停后等待恢复（秒）"
              :min="1"
              :max="3600"
              class="st-el-number mono"
              :class="{ 'st-field-invalid': Boolean(routingErrors.cooldownSec) }"
              :aria-invalid="Boolean(routingErrors.cooldownSec)"
            />
            <p v-if="routingErrors.cooldownSec" class="st-field-error" role="alert">{{ routingErrors.cooldownSec }}</p>
          </div>
          <div>
            <label class="st-label" :class="{ 'st-label--required': routingForm.canaryPercent > 0 }">试用后端</label>
            <UiSelect
              v-model="canaryValue"
              :options="canaryOptions"
              aria-label="试用后端"
              :class="{ 'st-field-invalid': Boolean(routingErrors.canaryBackendId) }"
              :aria-invalid="Boolean(routingErrors.canaryBackendId)"
            />
            <p v-if="routingErrors.canaryBackendId" class="st-field-error" role="alert">
              {{ routingErrors.canaryBackendId }}
            </p>
          </div>
          <div>
            <label class="st-label st-label--required">试用比例（%）</label>
            <el-input-number
              v-model="routingForm.canaryPercent"
              aria-label="试用比例（%）"
              :min="0"
              :max="100"
              class="st-el-number mono"
              :class="{ 'st-field-invalid': Boolean(routingErrors.canaryPercent) }"
              :aria-invalid="Boolean(routingErrors.canaryPercent)"
            />
            <p v-if="routingErrors.canaryPercent" class="st-field-error" role="alert">
              {{ routingErrors.canaryPercent }}
            </p>
            <p v-else class="st-hint">按订阅 ID 分配，比例内的订阅优先使用该后端</p>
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
            <label class="st-label" :class="{ 'st-label--required': routingForm.cacheEnabled }">缓存有效期（秒）</label>
            <el-input-number
              v-model="routingForm.cacheTtlSec"
              aria-label="缓存有效期（秒）"
              :min="1"
              :max="86400"
              :disabled="!routingForm.cacheEnabled"
              class="st-el-number mono"
              :class="{ 'st-field-invalid': Boolean(routingErrors.cacheTtlSec) }"
              :aria-invalid="Boolean(routingErrors.cacheTtlSec)"
            />
            <p v-if="routingErrors.cacheTtlSec" class="st-field-error" role="alert">{{ routingErrors.cacheTtlSec }}</p>
          </div>
          <div>
            <label class="st-label" :class="{ 'st-label--required': routingForm.cacheEnabled }">最多缓存条数</label>
            <el-input-number
              v-model="routingForm.cacheMaxEntries"
              aria-label="最多缓存条数"
              :min="1"
              :max="10000"
              :disabled="!routingForm.cacheEnabled"
              class="st-el-number mono"
              :class="{ 'st-field-invalid': Boolean(routingErrors.cacheMaxEntries) }"
              :aria-invalid="Boolean(routingErrors.cacheMaxEntries)"
            />
            <p v-if="routingErrors.cacheMaxEntries" class="st-field-error" role="alert">
              {{ routingErrors.cacheMaxEntries }}
            </p>
          </div>
          <div>
            <label class="st-label" :class="{ 'st-label--required': routingForm.cacheEnabled }">单条结果最大体积（字节）</label>
            <el-input-number
              v-model="routingForm.cacheMaxBodyBytes"
              aria-label="单条结果最大体积（字节）"
              :min="1024"
              :max="67108864"
              :disabled="!routingForm.cacheEnabled"
              class="st-el-number mono"
              :class="{ 'st-field-invalid': Boolean(routingErrors.cacheMaxBodyBytes) }"
              :aria-invalid="Boolean(routingErrors.cacheMaxBodyBytes)"
            />
            <p v-if="routingErrors.cacheMaxBodyBytes" class="st-field-error" role="alert">
              {{ routingErrors.cacheMaxBodyBytes }}
            </p>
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
      <div v-for="b in backends" :key="b.id" class="st-card st-backend-card st-zone-card st-zone-card--teal flex flex-col p-4">
        <div class="flex items-start gap-2.5">
          <span class="st-head-icon st-head-icon--teal mt-2"><Server class="h-3.5 w-3.5" /></span>
          <div class="min-w-0 flex-1">
            <div class="flex items-center justify-between gap-3">
              <h3 class="min-w-0 break-words font-display text-[0.98rem] font-semibold text-ink">
                {{ b.name }}
              </h3>
              <el-tag class="st-pill st-pill--dot shrink-0" :class="statusMeta(b).className">
                {{ statusMeta(b).label }}
              </el-tag>
            </div>
            <p
              class="mono mt-0.5 line-clamp-2 break-all text-[11px] leading-relaxed text-ink-3"
              :title="b.url"
            >
              {{ b.url }}
            </p>
          </div>
        </div>
        <div class="mt-2 flex items-center justify-between gap-2">
          <div class="flex min-w-0 flex-1 flex-wrap items-center gap-1.5">
            <el-tag class="st-pill">subconverter</el-tag>
            <el-tag v-if="b.source === 'managed'" class="st-pill st-pill--accent">托管后端</el-tag>
            <el-tag v-if="displayTags(b)" class="st-pill">{{ displayTags(b) }}</el-tag>
          </div>
          <span class="flex shrink-0 items-center gap-0.5">
            <el-button
              class="st-el-icon-btn h-8 w-8"
              title="编辑后端"
              aria-label="编辑后端"
              @click="openEdit(b)"
            >
              <Pencil class="h-3.5 w-3.5" />
            </el-button>
            <el-button
              class="st-el-icon-btn st-el-icon-btn--danger h-8 w-8"
              title="删除后端"
              aria-label="删除后端"
              @click="pendingDelete = b"
            >
              <Trash2 class="h-3.5 w-3.5" />
            </el-button>
          </span>
        </div>

        <div class="st-backend-stats mt-3 grid grid-cols-4 gap-2 p-2.5 text-center">
          <div>
            <div class="text-[11px] text-ink-3">请求</div>
            <div class="mono mt-0.5 text-sm font-medium text-ink">{{ b.requests }}</div>
          </div>
          <div>
            <div class="text-[11px] text-ink-3">失败</div>
            <div class="mono mt-0.5 text-sm font-medium" :class="b.failures > 0 ? 'text-danger' : 'text-ink'">
              {{ b.failures }}
            </div>
          </div>
          <div title="其他后端失败后，改由本后端处理的次数">
            <div class="text-[11px] text-ink-3">接手</div>
            <div class="mono mt-0.5 text-sm font-medium text-ink">{{ b.failoversIn }}</div>
          </div>
          <div>
            <div class="text-[11px] text-ink-3">延迟</div>
            <div class="mono mt-0.5 text-sm font-medium text-ink">{{ formatLatency(b) }}</div>
          </div>
        </div>

        <div class="mt-3 flex flex-wrap items-end gap-x-3 gap-y-2">
          <div
            class="flex h-[26px] min-w-[120px] max-w-[420px] flex-1 items-end justify-between gap-[3px]"
          >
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
          <span
            class="shrink-0 whitespace-nowrap text-[11px] text-ink-3"
            title="权重越高，分到的请求越多"
          >
            权重 {{ b.weight }}
            <template v-if="b.timeoutMs"> · 超时 {{ b.timeoutMs }} ms</template>
          </span>
        </div>

        <div class="mt-3 space-y-2 border-t border-line pt-3 text-[11px] leading-relaxed text-ink-3">
          <div class="flex flex-wrap items-center gap-x-4 gap-y-2">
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
          </div>
          <div v-if="b.version || b.checkedAt" class="flex flex-wrap items-start gap-x-4 gap-y-1">
            <span v-if="b.version" class="min-w-0 break-words">
              版本 <span class="mono break-words">{{ b.version }}</span>
            </span>
            <span v-if="b.checkedAt" class="shrink-0">最近检测 {{ formatTime(b.checkedAt) }}</span>
          </div>
        </div>

        <p
          v-if="b.lastError"
          class="mt-3 line-clamp-2 rounded-field bg-danger-soft px-3 py-2 text-[11px] leading-relaxed break-all text-danger"
          :title="b.lastError"
        >
          最近错误：{{ friendlyBackendError(b.lastError) }}
        </p>

        <div class="st-backend-card-actions mt-auto flex flex-wrap items-center gap-1.5 pt-4">
          <UiButton :disabled="probingId === b.id" @click="probe(b)" variant="quiet" size="sm" class="h-8 px-2.5">
            <Play class="h-3 w-3" />
            {{ probingId === b.id ? "检测中" : "检测连接" }}
          </UiButton>
          <UiButton :disabled="actionKey !== null" @click="runAction(b, 'readconf', '重载配置')" variant="ghost" size="sm" class="h-8 px-2.5">
            {{ actionKey === `${b.id}:readconf` ? "执行中" : "重载配置" }}
          </UiButton>
          <UiButton :disabled="actionKey !== null" @click="runAction(b, 'refreshrules', '刷新规则')" variant="ghost" size="sm" class="h-8 px-2.5">
            {{ actionKey === `${b.id}:refreshrules` ? "执行中" : "刷新规则" }}
          </UiButton>
          <UiButton :disabled="actionKey !== null" @click="runAction(b, 'flushcache', '清除后端缓存')" variant="ghost" size="sm" class="h-8 px-2.5">
            {{ actionKey === `${b.id}:flushcache` ? "执行中" : "清除后端缓存" }}
          </UiButton>
        </div>
      </div>
    </div>
    <div v-else class="st-card st-zone-card st-zone-card--amber"><EmptyState :icon="Server" title="尚未配置后端" /></div>

    <!-- Add/Edit modal -->
    <UiDialog
      :open="modal.open"
      :title="modal.mode === 'create' ? '添加后端' : `编辑后端 · ${modal.name}`"
      :description="modal.mode === 'create' && modal.addMode === 'converter' ? '自动关联已部署转换器并带出运行地址与 Token' : '保存后立即生效'"
      size="md"
      @update:open="(value) => !value && (modal.open = false)"
    >
      <form id="backend-modal-form" class="space-y-4" @submit.prevent="submitBackendForm">
        <el-alert
          v-if="modal.error"
          :title="modal.error"
          type="error"
          :closable="false"
          show-icon
          class="st-el-alert"
        />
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
              <el-icon class="is-loading"><RefreshCw class="h-3.5 w-3.5" /></el-icon>
              正在读取已部署转换器...
            </div>
            <div
              v-else-if="converterOptions.length === 0"
              class="rounded-card border border-line bg-soft p-4 text-center"
            >
              <p class="text-xs font-medium text-ink">尚未部署转换器</p>
              <p class="st-hint !mt-1">
                在「转换器」页部署 subconverter 后会自动登记为托管后端，也可以直接在这里关联。
              </p>
              <UiButton class="mt-3" variant="quiet" size="sm" @click="goManageConverters">
                <Server class="h-3.5 w-3.5" />
                前往转换器页安装
              </UiButton>
            </div>
            <template v-else>
              <div>
                <div class="flex items-center justify-between gap-2">
                  <label class="st-label st-label--required">选择已部署转换器</label>
                  <el-button
                    link
                    class="st-link-btn"
                    :disabled="loadingConverters"
                    @click="loadConverters"
                  >
                    <RefreshCw class="h-3 w-3" :class="{ 'animate-spin': loadingConverters }" />
                    刷新实例
                  </el-button>
                </div>
                <UiSelect
                  :model-value="modal.converterId !== null ? String(modal.converterId) : ''"
                  :options="converterOptions"
                  placeholder="选择转换器实例"
                  aria-label="选择已部署转换器"
                  :class="{ 'st-field-invalid': Boolean(modalErrors.converter) }"
                  :aria-invalid="Boolean(modalErrors.converter)"
                  @update:model-value="selectConverter"
                />
                <p v-if="modalErrors.converter" class="st-field-error" role="alert">{{ modalErrors.converter }}</p>
                <p v-else class="st-hint">会自动复用实例的运行地址和访问 Token，不需要手动填写。</p>
                <p v-if="convertersError" class="st-hint text-warn">{{ convertersError }}</p>
              </div>

              <div v-if="selectedConverter" class="rounded-card border border-line bg-soft p-3">
                <div class="flex flex-wrap items-center gap-1.5">
                  <span class="font-medium text-ink">{{ selectedConverter.name }}</span>
                  <el-tag class="st-pill">subconverter</el-tag>
                  <el-tag class="st-pill">Docker 容器</el-tag>
                  <el-tag
                    class="st-pill"
                    :class="selectedConverter.status === 'running' ? 'st-pill--ok' : 'st-pill--warn'"
                  >
                    {{ selectedConverter.status === "running" ? "运行中" : selectedConverter.status === "stopped" ? "已停止" : selectedConverter.status }}
                  </el-tag>
                  <el-tag v-if="selectedConverterLinkedBackend" class="st-pill st-pill--accent">
                    托管后端 #{{ selectedConverterLinkedBackend.id }}
                  </el-tag>
                  <el-tag v-else class="st-pill st-pill--warn">尚未登记后端</el-tag>
                </div>
                <p class="mono mt-1.5 truncate text-[11px] text-ink-3" :title="selectedConverter.url">
                  {{ selectedConverter.url || "实例启动后自动生成地址" }}
                </p>
              </div>

              <template v-if="selectedConverter">
                <template v-if="selectedConverterLinkedBackend">
                  <div class="rounded-field bg-ok-soft px-3 py-2 text-[11px] leading-relaxed text-ok">
                    这个转换器的地址和 Token 已经自动同步到托管后端，不用重复添加。需要调整权重、启停、超时或标签时，点击下方「编辑该托管后端」。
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
                        ? "保存时会自动使用实例当前的运行地址和 Token 创建托管后端，不需要手动填写。"
                        : "实例还没运行，请先到「转换器」页启动，再回来关联为托管后端。"
                    }}
                  </div>
                  <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
                    <div>
                      <label class="st-label st-label--required">权重（1–100）</label>
                      <el-input-number
                        v-model="modal.bindWeight"
                        aria-label="权重（1–100）"
                        :min="1"
                        :max="100"
                        class="st-el-number mono"
                        :class="{ 'st-field-invalid': Boolean(modalErrors.bindWeight) }"
                        :aria-invalid="Boolean(modalErrors.bindWeight)"
                      />
                      <p v-if="modalErrors.bindWeight" class="st-field-error" role="alert">{{ modalErrors.bindWeight }}</p>
                      <p v-else class="st-hint">默认 100；数值越大分到的请求越多</p>
                    </div>
                    <div>
                      <label class="st-label st-label--required">请求超时（毫秒）</label>
                      <el-input-number
                        v-model="modal.bindTimeoutMs"
                        aria-label="请求超时（毫秒）"
                        :min="0"
                        :max="120000"
                        class="st-el-number mono"
                        :class="{ 'st-field-invalid': Boolean(modalErrors.bindTimeoutMs) }"
                        :aria-invalid="Boolean(modalErrors.bindTimeoutMs)"
                      />
                      <p v-if="modalErrors.bindTimeoutMs" class="st-field-error" role="alert">{{ modalErrors.bindTimeoutMs }}</p>
                      <p v-else class="st-hint">填 0 使用全局超时设置</p>
                    </div>
                    <div class="sm:col-span-2">
                      <label class="st-label">标签</label>
                      <el-input v-model="modal.bindTags"
                        aria-label="标签" placeholder="例如 东京 / 高配 / 备用" />
                      <p class="st-hint">自定义标签会原样保留；系统会自动维护托管与转换器标记。</p>
                    </div>
                  </div>
                  <div class="flex flex-wrap items-center gap-6 border-t border-line pt-4">
                    <label class="flex items-center gap-2.5 text-xs text-ink-2">
                      <UiSwitch v-model="modal.bindEnabled" label="启用后端" />
                      启用
                    </label>
                    <label class="flex items-center gap-2.5 text-xs text-ink-2">
                      <UiSwitch v-model="modal.bindDrain" :disabled="!modal.bindEnabled" label="暂停接新请求" />
                      暂停接新请求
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
            <label class="st-label st-label--required">后端名称</label>
            <el-input
              v-model="modal.name"
              aria-label="后端名称"
              placeholder="例如 主力-东京"
              :disabled="modal.isManaged"
              :class="{ 'st-field-invalid': Boolean(modalErrors.name) }"
              :aria-invalid="Boolean(modalErrors.name)"
            />
            <p v-if="modalErrors.name" class="st-field-error" role="alert">{{ modalErrors.name }}</p>
          </div>
          <div>
            <label class="st-label st-label--required">权重（1–100）</label>
            <el-input-number
              v-model="modal.weight"
              aria-label="权重（1–100）"
              :min="1"
              :max="100"
              class="st-el-number mono"
              :class="{ 'st-field-invalid': Boolean(modalErrors.weight) }"
              :aria-invalid="Boolean(modalErrors.weight)"
            />
            <p v-if="modalErrors.weight" class="st-field-error" role="alert">{{ modalErrors.weight }}</p>
            <p v-else class="st-hint">数值越大，分到的请求越多</p>
          </div>
          <div class="sm:col-span-2">
            <label class="st-label" :class="{ 'st-label--required': !modal.isManaged }">后端地址</label>
            <el-input
              v-model="modal.url"
              aria-label="后端地址"
              :disabled="modal.isManaged"
              placeholder="http://127.0.0.1:25500"
              class="mono"
              :class="{ 'st-field-invalid': Boolean(modalErrors.url) && !modal.isManaged }"
              :aria-invalid="Boolean(modalErrors.url) && !modal.isManaged"
            />
            <p v-if="modalErrors.url && !modal.isManaged" class="st-field-error" role="alert">{{ modalErrors.url }}</p>
            <p v-if="modal.isManaged" class="st-hint">
              托管后端的地址和 Token 由转换器实例自动维护，这里只需要调整权重、启停、超时和标签。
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
            <label class="st-label">访问 Token</label>
            <el-input
              v-model="modal.token"
              aria-label="访问 Token"
              type="password"
              show-password
              autocomplete="new-password"
              :disabled="modal.clearToken || modal.isManaged"
              :placeholder="
                modal.mode === 'edit' && modal.hasToken && !modal.clearToken
                  ? '留空则保持现有 Token 不变'
                  : '填写后端访问 Token；不需要鉴权可留空'
              "
              class="mono"
            />
            <div v-if="modal.mode === 'edit' && modal.hasToken" class="mt-2 flex items-center justify-between gap-2">
              <p class="st-hint !mt-0">Token 只保存在服务端，不会明文显示</p>
              <UiButton @click="modal.clearToken = !modal.clearToken" variant="ghost" size="sm" class="h-7 px-2 text-[0.72rem]">
                {{ modal.clearToken ? "取消清除" : "清除已保存 Token" }}
              </UiButton>
            </div>
          </div>
          <div>
            <label class="st-label st-label--required">请求超时（毫秒）</label>
            <el-input-number
              v-model="modal.timeoutMs"
              aria-label="请求超时（毫秒）"
              :min="0"
              :max="120000"
              class="st-el-number mono"
              :class="{ 'st-field-invalid': Boolean(modalErrors.timeoutMs) }"
              :aria-invalid="Boolean(modalErrors.timeoutMs)"
            />
            <p v-if="modalErrors.timeoutMs" class="st-field-error" role="alert">{{ modalErrors.timeoutMs }}</p>
            <p v-else class="st-hint">填 0 使用全局超时设置</p>
          </div>
          <div>
            <label class="st-label">标签</label>
            <el-input v-model="modal.tags"
              aria-label="标签" placeholder="例如 东京 / 高配 / 备用" />
          </div>
        </div>

        <div class="flex flex-wrap items-center gap-6 border-t border-line pt-4">
          <label class="flex items-center gap-2.5 text-xs text-ink-2">
            <UiSwitch v-model="modal.enabled" label="启用后端" />
            启用
          </label>
          <label class="flex items-center gap-2.5 text-xs text-ink-2">
            <UiSwitch v-model="modal.drain" :disabled="!modal.enabled" label="暂停接新请求" />
            暂停接新请求
          </label>
        </div>
        </template>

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
