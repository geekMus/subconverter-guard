<script setup lang="ts">
import type {
  BackendView,
  CatalogEngine,
  ConverterActionResponse,
  ConverterInstanceView,
  ConverterSettingsView,
  ConverterTestResult,
  RouteSimulationResult,
  RoutingRule,
  RoutingSettings,
  WeightSuggestionItem,
  WeightSuggestionsResponse,
} from "@shared/types";
import {
  Activity,
  ArrowDown,
  ArrowUp,
  Boxes,
  Download,
  FileText,
  FlaskConical,
  Play,
  Plus,
  RefreshCw,
  RotateCcw,
  Save,
  Server,
  Settings2,
  Square,
  Trash2,
} from "lucide-vue-next";
import { computed, onBeforeUnmount, onMounted, reactive, ref, watch } from "vue";
import { api } from "../api";
import { formatTime } from "../format";
import ConfirmDialog from "./ui/ConfirmDialog.vue";
import DraftSaveBar from "./ui/DraftSaveBar.vue";
import EmptyState from "./ui/EmptyState.vue";
import UiButton from "./ui/UiButton.vue";
import UiDialog from "./ui/UiDialog.vue";
import UiSelect from "./ui/UiSelect.vue";
import UiSwitch from "./ui/UiSwitch.vue";

const emit = defineEmits<{
  notify: [msg: string, tone?: "ok" | "err"];
  refresh: [];
  dirtyChange: [dirty: boolean, count: number];
}>();

const loading = ref(true);
const loadError = ref("");
const busyKey = ref<string | null>(null);

const catalogEngines = ref<CatalogEngine[]>([]);
const catalogWarnings = ref<string[]>([]);
const instances = ref<ConverterInstanceView[]>([]);
const converterSettings = ref<ConverterSettingsView | null>(null);
const poolBackends = ref<BackendView[]>([]);
const routing = ref<RoutingSettings | null>(null);
const weight = ref<WeightSuggestionsResponse | null>(null);
const loadingWeight = ref(false);

const DRIVER_LABELS: Record<string, string> = {
  docker: "Docker 容器",
  process: "受管进程",
};

const ENGINE_LABELS: Record<string, string> = {
  subconverter: "subconverter",
  adapter: "adapter 协议",
};

function errMessage(err: unknown): string {
  return err instanceof Error ? err.message : "未知错误";
}

function splitList(raw: string): string[] {
  return raw
    .split(/[,\s，]+/)
    .map((item) => item.trim())
    .filter(Boolean);
}

function shortDigest(value: string): string {
  if (!value) return "—";
  const cleaned = value.replace(/^sha256:/, "");
  return cleaned.slice(0, 12);
}

function statusMeta(inst: ConverterInstanceView): { label: string; className: string } {
  if (inst.status === "running") return { label: "运行中", className: "st-pill--ok" };
  if (inst.status === "stopped") return { label: "已停止", className: "" };
  if (inst.status === "creating") return { label: "创建中", className: "st-pill--warn" };
  if (inst.status === "error") return { label: "异常", className: "st-pill--danger" };
  return { label: inst.status, className: "" };
}

function capabilitySummary(targets: string[], features: string[], limit = 4): string {
  if (targets.length === 0 && features.length === 0) return "未配置能力画像（作为通配后端）";
  const parts: string[] = [];
  const targetText = targets.slice(0, limit).join(" / ") + (targets.length > limit ? " +" + (targets.length - limit) : "");
  const featureText = features.slice(0, limit).join(" / ") + (features.length > limit ? " +" + (features.length - limit) : "");
  if (targets.length > 0) parts.push("格式：" + (targetText || "—"));
  if (features.length > 0) parts.push("特性：" + (featureText || "—"));
  return parts.join(" · ");
}

async function loadWeight() {
  loadingWeight.value = true;
  try {
    weight.value = await api.weightSuggestions();
  } catch {
    weight.value = null;
  } finally {
    loadingWeight.value = false;
  }
}

function rebuildRuleForms() {
  const rules = routing.value?.rules ?? [];
  ruleForms.value = rules.map((rule) => ruleToForm(rule));
  filterDraft.value = routing.value?.capabilityFilterEnabled !== false;
}

async function loadAll() {
  loading.value = true;
  loadError.value = "";
  try {
    const [catalogRes, listRes, routingRes, poolRes, weightRes] = await Promise.all([
      api.converterCatalog(),
      api.converters(),
      api.getRouting(),
      api.backends(),
      api.weightSuggestions().catch(() => null),
    ]);
    catalogEngines.value = catalogRes.engines;
    catalogWarnings.value = catalogRes.warnings ?? [];
    instances.value = listRes.items;
    converterSettings.value = {
      dockerApiUrl: listRes.settings.dockerApiUrl,
      dockerNetwork: listRes.settings.dockerNetwork,
      dockerConfigured: listRes.settings.dockerConfigured,
      convertersDir: catalogRes.defaults.convertersDir,
      autoUpdateCheckIntervalSec: 0,
    };
    dockerForm.dockerApiUrl = listRes.settings.dockerApiUrl;
    dockerForm.dockerNetwork = listRes.settings.dockerNetwork;
    routing.value = routingRes;
    rebuildRuleForms();
    poolBackends.value = poolRes.items;
    weight.value = weightRes;
  } catch (err) {
    loadError.value = errMessage(err);
    emit("notify", "加载转换器数据失败：" + loadError.value, "err");
  } finally {
    loading.value = false;
  }
}

async function reloadInstances() {
  try {
    const listRes = await api.converters();
    instances.value = listRes.items;
    converterSettings.value = converterSettings.value
      ? { ...converterSettings.value, ...listRes.settings }
      : null;
  } catch {
    // keep existing list
  }
}

// ---------------------------------------------------------------------------
// Docker settings
// ---------------------------------------------------------------------------
const dockerForm = reactive({ dockerApiUrl: "", dockerNetwork: "" });
const savingSettings = ref(false);
const testingSettings = ref(false);
const testResult = ref<ConverterTestResult | null>(null);

async function saveDockerSettings() {
  if (savingSettings.value) return;
  savingSettings.value = true;
  try {
    const res = await api.saveConverterSettings({
      dockerApiUrl: dockerForm.dockerApiUrl.trim(),
      dockerNetwork: dockerForm.dockerNetwork.trim(),
    });
    dockerForm.dockerApiUrl = res.dockerApiUrl;
    dockerForm.dockerNetwork = res.dockerNetwork;
    if (converterSettings.value) {
      converterSettings.value = {
        ...converterSettings.value,
        dockerApiUrl: res.dockerApiUrl,
        dockerNetwork: res.dockerNetwork,
        dockerConfigured: res.dockerConfigured,
      };
    }
    testResult.value = null;
    emit("notify", "Docker 设置已保存", "ok");
  } catch (err) {
    emit("notify", "保存 Docker 设置失败：" + errMessage(err), "err");
  } finally {
    savingSettings.value = false;
  }
}

async function testDockerSettings() {
  if (testingSettings.value) return;
  testingSettings.value = true;
  testResult.value = null;
  try {
    const res = await api.testConverterSettings({
      dockerApiUrl: dockerForm.dockerApiUrl.trim(),
      dockerNetwork: dockerForm.dockerNetwork.trim(),
    });
    testResult.value = res;
    if (res.ok) {
      emit("notify", "Docker API 连接正常（API " + (res.apiVersion ?? "?") + "）", "ok");
    } else {
      emit("notify", "Docker API 连接失败：" + (res.error ?? "未知错误"), "err");
    }
  } catch (err) {
    testResult.value = { ok: false, error: errMessage(err) };
    emit("notify", "测试连接失败：" + errMessage(err), "err");
  } finally {
    testingSettings.value = false;
  }
}

// ---------------------------------------------------------------------------
// Install modal
// ---------------------------------------------------------------------------
const installModal = reactive({
  open: false,
  engine: "subconverter",
  driver: "docker",
  name: "",
  image: "",
  port: 25500,
  command: "",
  argsText: "",
  envText: "",
  binaryUrl: "",
  binarySha256: "",
  healthUrl: "",
  autoUpdate: false,
  updateIntervalSec: 3600,
  capTargets: "",
  capFeatures: "",
  submitting: false,
  error: "",
});

const engineOptions = computed(() =>
  catalogEngines.value.map((entry) => ({ value: entry.id, label: entry.name })),
);
const driverOptions = [
  { value: "docker", label: "Docker 容器（托管实例）" },
  { value: "process", label: "本地受管进程（非 Docker）" },
];
const selectedCatalogEngine = computed(
  () => catalogEngines.value.find((entry) => entry.id === installModal.engine) ?? null,
);

function applyEngineDefaults(engineId: string) {
  const entry = catalogEngines.value.find((item) => item.id === engineId);
  if (!entry) return;
  installModal.image = entry.image;
  installModal.port = entry.defaultPort || (engineId === "adapter" ? 8080 : 25500);
}

function openInstall(engineId = "subconverter", driver: "docker" | "process" = "docker") {
  Object.assign(installModal, {
    open: true,
    engine: engineId,
    driver,
    name: "",
    image: "",
    port: engineId === "adapter" ? 8080 : 25500,
    command: "",
    argsText: "",
    envText: "",
    binaryUrl: "",
    binarySha256: "",
    healthUrl: "",
    autoUpdate: false,
    updateIntervalSec: 3600,
    capTargets: "",
    capFeatures: "",
    submitting: false,
    error: "",
  });
  applyEngineDefaults(engineId);
}

function parseEnvText(raw: string): Record<string, string> {
  const env: Record<string, string> = {};
  for (const line of raw.split("\n")) {
    const trimmed = line.trim();
    if (!trimmed || trimmed.startsWith("#")) continue;
    const idx = trimmed.indexOf("=");
    if (idx <= 0) continue;
    env[trimmed.slice(0, idx).trim()] = trimmed.slice(idx + 1).trim();
  }
  return env;
}

async function submitInstall() {
  if (installModal.submitting) return;
  const name = installModal.name.trim();
  if (name.length < 2) {
    installModal.error = "请输入 2-40 个字符的实例名称（字母、数字、-、_）";
    return;
  }
  const port = Number(installModal.port) || 0;
  if (port < 1 || port > 65535) {
    installModal.error = "端口需在 1–65535 之间";
    return;
  }
  const payload: Record<string, unknown> = {
    name,
    engine: installModal.engine,
    driver: installModal.driver,
    port,
    autoUpdate: installModal.autoUpdate,
    updateIntervalSec: Math.min(86400, Math.max(60, Number(installModal.updateIntervalSec) || 3600)),
  };
  if (installModal.driver === "docker") {
    if (!installModal.image.trim()) {
      installModal.error = "Docker 模式需要填写镜像地址";
      return;
    }
    payload.image = installModal.image.trim();
  } else {
    const command = installModal.command.trim();
    const binaryUrl = installModal.binaryUrl.trim();
    if (!command && !binaryUrl) {
      installModal.error = "进程模式需要填写启动命令或二进制下载地址";
      return;
    }
    payload.command = command;
    payload.args = installModal.argsText.split("\n").map((line) => line.trim()).filter(Boolean);
    payload.env = parseEnvText(installModal.envText);
    payload.binaryUrl = binaryUrl;
    payload.binarySha256 = installModal.binarySha256.trim();
    payload.healthUrl = installModal.healthUrl.trim();
  }
  if (installModal.engine === "subconverter") {
    const targets = splitList(installModal.capTargets);
    const features = splitList(installModal.capFeatures);
    if (targets.length > 0 || features.length > 0) {
      payload.capabilities = { targets, features, verified: false, source: "manual" };
    }
  }
  installModal.submitting = true;
  installModal.error = "";
  try {
    const res = await api.installConverter(payload as never);
    installModal.open = false;
    emit("notify", "已安装并启动转换器：" + res.instance.name, "ok");
    await loadAll();
    emit("refresh");
  } catch (err) {
    installModal.error = errMessage(err);
    await reloadInstances();
    emit("refresh");
  } finally {
    installModal.submitting = false;
  }
}

// ---------------------------------------------------------------------------
// Instance actions
// ---------------------------------------------------------------------------
const pendingDelete = ref<ConverterInstanceView | null>(null);
const deleting = ref(false);
const logsDialog = reactive({ open: false, title: "", text: "", loading: false });

async function instanceAction(inst: ConverterInstanceView, action: string) {
  const key = inst.id + ":" + action;
  if (busyKey.value) return;
  busyKey.value = key;
  const labels: Record<string, string> = {
    start: "启动",
    stop: "停止",
    restart: "重启",
    check: "检查更新",
    update: "更新",
    rollback: "回滚",
  };
  try {
    let res: ConverterActionResponse;
    if (action === "start") res = await api.startConverter(inst.id);
    else if (action === "stop") res = await api.stopConverter(inst.id);
    else if (action === "restart") res = await api.restartConverter(inst.id);
    else if (action === "check") res = await api.checkConverterUpdate(inst.id);
    else if (action === "update") res = await api.updateConverter(inst.id);
    else res = await api.rollbackConverter(inst.id);
    if (action === "check") {
      if (res.updateAvailable) {
        emit("notify", "实例「" + inst.name + "」发现新版本：" + shortDigest(res.latest ?? ""), "ok");
      } else {
        emit("notify", "实例「" + inst.name + "」已是最新版本", "ok");
      }
    } else if (action === "update") {
      emit("notify", res.message ?? (res.updated ? "更新成功" : "已是最新版本"), "ok");
    } else if (action === "rollback") {
      emit("notify", res.message ?? "已回滚到上一个版本", "ok");
    } else {
      emit("notify", res.message ?? ("实例「" + inst.name + "」" + (labels[action] ?? "操作") + "成功"), "ok");
    }
    await loadAll();
    emit("refresh");
  } catch (err) {
    emit("notify", "实例「" + inst.name + "」" + (labels[action] ?? "操作") + "失败：" + errMessage(err), "err");
    await reloadInstances();
  } finally {
    busyKey.value = null;
  }
}

async function toggleAutoUpdate(inst: ConverterInstanceView) {
  const key = "auto:" + inst.id;
  if (busyKey.value) return;
  busyKey.value = key;
  try {
    await api.patchConverter(inst.id, { autoUpdate: !inst.autoUpdate });
    emit("notify", "已" + (!inst.autoUpdate ? "开启" : "关闭") + "实例「" + inst.name + "」的自动更新", "ok");
    await reloadInstances();
  } catch (err) {
    emit("notify", "修改自动更新失败：" + errMessage(err), "err");
  } finally {
    busyKey.value = null;
  }
}

async function changeInterval(inst: ConverterInstanceView, event: Event) {
  const raw = Number((event.target as HTMLInputElement).value);
  const interval = Math.min(86400, Math.max(60, Math.round(raw || 3600)));
  if (interval === inst.updateIntervalSec) return;
  try {
    await api.patchConverter(inst.id, { updateIntervalSec: interval });
    emit("notify", "已更新检查间隔为 " + interval + " 秒", "ok");
    await reloadInstances();
  } catch (err) {
    emit("notify", "修改检查间隔失败：" + errMessage(err), "err");
  }
}

async function viewLogs(inst: ConverterInstanceView) {
  logsDialog.open = true;
  logsDialog.title = "实例日志 · " + inst.name;
  logsDialog.text = "";
  logsDialog.loading = true;
  try {
    const res = await api.converterLogs(inst.id, 300);
    logsDialog.text = res.logs || "（暂无日志输出）";
  } catch (err) {
    logsDialog.text = "读取日志失败：" + errMessage(err);
  } finally {
    logsDialog.loading = false;
  }
}

async function confirmDeleteInstance() {
  const target = pendingDelete.value;
  if (!target || deleting.value) return;
  deleting.value = true;
  try {
    await api.deleteConverter(target.id);
    pendingDelete.value = null;
    emit("notify", "已卸载转换器实例：" + target.name, "ok");
    await loadAll();
    emit("refresh");
  } catch (err) {
    emit("notify", "卸载失败：" + errMessage(err), "err");
  } finally {
    deleting.value = false;
  }
}

async function runAutoUpdate() {
  if (busyKey.value) return;
  busyKey.value = "auto-update";
  try {
    const res = await api.runConverterAutoUpdate();
    const updated = res.results.filter((item) => item.updated).length;
    emit(
      "notify",
      "自动更新检查完成：处理 " + res.results.length + " 个实例，" + updated + " 个已更新",
      "ok",
    );
    await loadAll();
    emit("refresh");
  } catch (err) {
    emit("notify", "执行自动更新检查失败：" + errMessage(err), "err");
  } finally {
    busyKey.value = null;
  }
}

// ---------------------------------------------------------------------------
// Routing rules editor
// ---------------------------------------------------------------------------
interface RuleForm {
  id: string;
  name: string;
  enabled: boolean;
  targets: string;
  pathPrefix: string;
  queryKeys: string;
  queryContainsText: string;
  subIdContains: string;
  domainContains: string;
  userAgentContains: string;
  requireTarget: boolean;
  requireFeatures: string;
  allowedBackends: number[];
  requiredTags: string;
  allowUnconfigured: boolean;
  fallbackAny: boolean;
}

const filterDraft = ref(true);
const ruleForms = ref<RuleForm[]>([]);
const savingRules = ref(false);

function ruleToForm(rule: RoutingRule): RuleForm {
  return {
    id: rule.id,
    name: rule.name,
    enabled: rule.enabled,
    targets: (rule.match?.targets ?? []).join(", "),
    pathPrefix: rule.match?.pathPrefix ?? "",
    queryKeys: (rule.match?.queryKeys ?? []).join(", "),
    queryContainsText: (rule.match?.queryContains ?? [])
      .map((pair) => pair.key + "=" + pair.value)
      .join("\n"),
    subIdContains: rule.match?.subIdContains ?? "",
    domainContains: rule.match?.domainContains ?? "",
    userAgentContains: rule.match?.userAgentContains ?? "",
    requireTarget: rule.action?.requireTarget === true,
    requireFeatures: (rule.action?.requireFeatures ?? []).join(", "),
    allowedBackends: Array.isArray(rule.action?.allowedBackends) ? [...rule.action.allowedBackends] : [],
    requiredTags: (rule.action?.requiredTags ?? []).join(", "),
    allowUnconfigured: rule.action?.allowUnconfigured === true,
    fallbackAny: rule.action?.fallbackAny !== false,
  };
}

function formsToRules(): RoutingRule[] {
  return ruleForms.value.map((form) => ({
    id: form.id.trim(),
    name: form.name.trim(),
    enabled: form.enabled,
    match: {
      targets: splitList(form.targets).map((item) => item.toLowerCase()),
      pathPrefix: form.pathPrefix.trim(),
      queryKeys: splitList(form.queryKeys).map((item) => item.toLowerCase()),
      queryContains: form.queryContainsText
        .split("\n")
        .map((line) => line.trim())
        .filter(Boolean)
        .map((line) => {
          const idx = line.indexOf("=");
          if (idx <= 0) return { key: line.toLowerCase(), value: "" };
          return {
            key: line.slice(0, idx).trim().toLowerCase(),
            value: line.slice(idx + 1).trim(),
          };
        }),
      subIdContains: form.subIdContains.trim(),
      domainContains: form.domainContains.trim(),
      userAgentContains: form.userAgentContains.trim(),
    },
    action: {
      requireTarget: form.requireTarget,
      requireFeatures: splitList(form.requireFeatures).map((item) => item.toLowerCase()),
      allowedBackends: Array.from(new Set(form.allowedBackends)),
      requiredTags: splitList(form.requiredTags).map((item) => item.toLowerCase()),
      allowUnconfigured: form.allowUnconfigured,
      fallbackAny: form.fallbackAny,
    },
  }));
}

const rulesDirty = computed(() => {
  if (!routing.value) return false;
  if (filterDraft.value !== (routing.value.capabilityFilterEnabled !== false)) return true;
  return JSON.stringify(formsToRules()) !== JSON.stringify(routing.value.rules ?? []);
});

const routingDirtyCount = computed(() => {
  if (!routing.value) return 0;
  let count = filterDraft.value !== (routing.value.capabilityFilterEnabled !== false) ? 1 : 0;
  const current = formsToRules();
  const saved = routing.value.rules ?? [];
  const max = Math.max(current.length, saved.length);
  for (let i = 0; i < max; i++) {
    if (JSON.stringify(current[i] ?? null) !== JSON.stringify(saved[i] ?? null)) count += 1;
  }
  return count;
});

watch(
  [rulesDirty, routingDirtyCount],
  ([dirty, count]) => emit("dirtyChange", dirty, dirty ? count : 0),
  { immediate: true },
);

onBeforeUnmount(() => emit("dirtyChange", false, 0));

function addRule() {
  ruleForms.value.push({
    id: "rule-" + Date.now(),
    name: "规则 " + (ruleForms.value.length + 1),
    enabled: true,
    targets: "",
    pathPrefix: "",
    queryKeys: "",
    queryContainsText: "",
    subIdContains: "",
    domainContains: "",
    userAgentContains: "",
    requireTarget: false,
    requireFeatures: "",
    allowedBackends: [],
    requiredTags: "",
    allowUnconfigured: false,
    fallbackAny: true,
  });
}

function removeRule(index: number) {
  ruleForms.value.splice(index, 1);
}

function moveRule(index: number, delta: number) {
  const target = index + delta;
  if (target < 0 || target >= ruleForms.value.length) return;
  const item = ruleForms.value[index];
  if (!item) return;
  ruleForms.value.splice(index, 1);
  ruleForms.value.splice(target, 0, item);
}

function toggleAllowedBackend(form: RuleForm, backendId: number) {
  const idx = form.allowedBackends.indexOf(backendId);
  if (idx >= 0) form.allowedBackends.splice(idx, 1);
  else form.allowedBackends.push(backendId);
}

async function saveRules() {
  if (savingRules.value || !routing.value || !rulesDirty.value) return;
  savingRules.value = true;
  try {
    const saved = await api.saveRouting({
      ...routing.value,
      capabilityFilterEnabled: filterDraft.value,
      rules: formsToRules(),
    });
    routing.value = saved;
    rebuildRuleForms();
    emit("notify", "路由规则已保存并生效", "ok");
    emit("refresh");
  } catch (err) {
    emit("notify", "保存路由规则失败：" + errMessage(err), "err");
  } finally {
    savingRules.value = false;
  }
}

function resetRules() {
  if (savingRules.value) return;
  rebuildRuleForms();
  emit("notify", "已放弃未保存的规则修改", "ok");
}

// ---------------------------------------------------------------------------
// Route simulator
// ---------------------------------------------------------------------------
const simForm = reactive({
  target: "clash",
  path: "/sub",
  query: "target=clash&url=https%3A%2F%2Fexample.com%2Fsub&rename=true",
  subId: "",
  domain: "",
  userAgent: "",
});
const simResult = ref<RouteSimulationResult | null>(null);
const simulating = ref(false);

async function runSimulation() {
  if (simulating.value) return;
  simulating.value = true;
  try {
    simResult.value = await api.simulateRoute({
      target: simForm.target.trim(),
      path: simForm.path.trim(),
      query: simForm.query.trim(),
      subId: simForm.subId.trim(),
      domain: simForm.domain.trim(),
      userAgent: simForm.userAgent.trim(),
    });
  } catch (err) {
    emit("notify", "路由模拟失败：" + errMessage(err), "err");
  } finally {
    simulating.value = false;
  }
}

// ---------------------------------------------------------------------------
// Weight suggestions
// ---------------------------------------------------------------------------
async function applyWeight(item: WeightSuggestionItem) {
  const key = "weight:" + item.backendId;
  if (busyKey.value) return;
  busyKey.value = key;
  try {
    await api.updateBackend(item.backendId, { weight: item.suggestedWeight });
    emit("notify", "已将后端「" + item.name + "」权重调整为 " + item.suggestedWeight, "ok");
    await loadWeight();
    emit("refresh");
  } catch (err) {
    emit("notify", "应用权重建议失败：" + errMessage(err), "err");
  } finally {
    busyKey.value = null;
  }
}

async function refreshWeight() {
  await loadWeight();
  emit("notify", "已刷新权重建议", "ok");
}

onMounted(() => {
  void loadAll();
});
</script>

<template>
  <div class="st-page st-converters-page">
    <DraftSaveBar
      v-if="rulesDirty"
      :dirty="rulesDirty"
      :dirty-count="routingDirtyCount"
      :saving="savingRules"
      hint="保存后立即生效并清空结果缓存 · 规则按顺序首个匹配"
      save-label="保存路由规则"
      @save="saveRules"
      @reset="resetRules"
    />

    <nav class="st-anchor-nav" aria-label="转换器分组">
      <a class="st-anchor-link" href="#converters-instances">托管实例</a>
      <a class="st-anchor-link" href="#converters-catalog">转换器目录</a>
      <a class="st-anchor-link" href="#converters-rules">路由规则</a>
      <a class="st-anchor-link" href="#converters-simulate">路由模拟</a>
      <a class="st-anchor-link" href="#converters-docker">Docker 设置</a>
      <a class="st-anchor-link" href="#converters-weights">权重建议</a>
    </nav>

    <div
      v-if="loading && instances.length === 0 && catalogEngines.length === 0"
      class="st-card flex items-center justify-center gap-2.5 px-5 py-16 text-xs text-ink-3"
    >
      <span class="st-spinner" />
      正在加载转换器数据...
    </div>

    <div
      v-else-if="loadError && instances.length === 0 && catalogEngines.length === 0"
      class="st-card flex flex-col items-center gap-3 px-5 py-14 text-center"
    >
      <p class="text-sm font-medium text-danger">加载转换器数据失败：{{ loadError }}</p>
      <UiButton @click="loadAll" variant="quiet" size="sm">
        <RefreshCw class="h-3.5 w-3.5" />
        重新加载
      </UiButton>
    </div>

    <template v-else>
      <!-- Instances -->
      <section id="converters-instances" class="st-card p-4">
        <div class="flex flex-wrap items-center justify-between gap-3">
          <div class="st-card-head-main">
            <span class="st-head-icon st-head-icon--blue"><Boxes class="h-3.5 w-3.5" /></span>
            <h3 class="st-section-title">托管转换器实例</h3>
            <span class="st-pill">{{ instances.length }} 个实例</span>
            <span v-if="converterSettings && !converterSettings.dockerConfigured" class="st-pill st-pill--warn">Docker 未配置</span>
          </div>
          <div class="flex flex-wrap items-center gap-2">
            <UiButton :disabled="loading" @click="loadAll" variant="quiet" size="sm">
              <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': loading }" />
              刷新
            </UiButton>
            <UiButton :disabled="busyKey !== null" @click="runAutoUpdate" variant="quiet" size="sm">
              <Download class="h-3.5 w-3.5" />
              {{ busyKey === "auto-update" ? "检查中" : "立即执行自动更新检查" }}
            </UiButton>
            <UiButton @click="openInstall('subconverter', 'docker')" variant="primary" size="sm">
              <Plus class="h-3.5 w-3.5" />
              安装转换器
            </UiButton>
          </div>
        </div>
        <p class="st-hint mt-2">
          托管实例会自动登记为「托管后端」并纳入能力路由；托管后端的地址、Token、引擎与能力由实例管理，无法在后端页直接修改或删除。
        </p>

        <div v-if="instances.length > 0" class="st-auto-grid mt-4">
          <div v-for="inst in instances" :key="inst.id" class="st-card st-backend-card flex flex-col p-4">
            <div class="flex items-start justify-between gap-3">
              <div class="flex min-w-0 items-center gap-2.5">
                <span class="st-head-icon st-head-icon--teal"><Server class="h-3.5 w-3.5" /></span>
                <div class="min-w-0">
                  <div class="flex flex-wrap items-center gap-2">
                    <h3 class="truncate font-display text-[0.98rem] font-semibold text-ink">{{ inst.name }}</h3>
                    <span class="st-pill">{{ ENGINE_LABELS[inst.engine] ?? inst.engine }}</span>
                    <span class="st-pill">{{ DRIVER_LABELS[inst.driver] ?? inst.driver }}</span>
                    <span v-if="inst.autoUpdate" class="st-pill st-pill--accent">自动更新</span>
                  </div>
                  <p class="mono mt-0.5 truncate text-[11px] text-ink-3" :title="inst.url">{{ inst.url || "未登记后端地址" }}</p>
                </div>
              </div>
              <span class="st-pill st-pill--dot shrink-0" :class="statusMeta(inst).className">
                {{ statusMeta(inst).label }}
              </span>
            </div>

            <dl class="mt-3 space-y-1.5 text-[11px] text-ink-3">
              <div class="flex items-start justify-between gap-3">
                <dt class="shrink-0">镜像 / 程序</dt>
                <dd class="mono min-w-0 text-right break-all text-ink-2">{{ inst.driver === "docker" ? (inst.image || "—") : (inst.binaryPath || inst.command || "—") }}</dd>
              </div>
              <div class="flex items-start justify-between gap-3">
                <dt class="shrink-0">当前版本</dt>
                <dd class="mono text-right text-ink-2" :title="inst.currentDigest">{{ shortDigest(inst.currentDigest || inst.imageId) }}</dd>
              </div>
              <div class="flex items-start justify-between gap-3">
                <dt class="shrink-0">端口 / 后端</dt>
                <dd class="mono text-right text-ink-2">
                  {{ inst.port }} · {{ inst.backendId ? ("#" + inst.backendId) : "未登记" }}
                </dd>
              </div>
              <div class="flex items-start justify-between gap-3">
                <dt class="shrink-0">最近检查</dt>
                <dd class="text-right text-ink-2">{{ inst.lastCheckedAt ? formatTime(inst.lastCheckedAt) : "尚未检查" }}</dd>
              </div>
              <div v-if="inst.lastUpdateAt" class="flex items-start justify-between gap-3">
                <dt class="shrink-0">最近更新</dt>
                <dd class="text-right text-ink-2">{{ formatTime(inst.lastUpdateAt) }}</dd>
              </div>
            </dl>

            <p class="mt-3 rounded-field bg-soft px-3 py-2 text-[11px] leading-relaxed text-ink-2">
              {{ capabilitySummary(inst.capabilities.targets, inst.capabilities.features) }}
            </p>

            <p v-if="inst.lastError" class="mt-2 rounded-field bg-danger-soft px-3 py-2 text-[11px] leading-relaxed break-all text-danger">
              {{ inst.lastError }}
            </p>

            <div class="mt-3 flex flex-wrap items-center gap-x-4 gap-y-2 border-t border-line pt-3 text-[11px] text-ink-3">
              <span class="flex items-center gap-2">
                <UiSwitch
                  :model-value="inst.autoUpdate"
                  :disabled="busyKey !== null"
                  :label="inst.autoUpdate ? '关闭自动更新' : '开启自动更新'"
                  @update:model-value="toggleAutoUpdate(inst)"
                />
                自动更新
              </span>
              <label class="flex items-center gap-1.5">
                间隔
                <input
                  type="number"
                  min="60"
                  max="86400"
                  class="field mono !w-[92px] !py-1 !text-[11px]"
                  :value="inst.updateIntervalSec"
                  :disabled="busyKey !== null"
                  @change="changeInterval(inst, $event)"
                />
                秒
              </label>
              <span v-if="inst.hasPreviousVersion" class="st-pill">可回滚</span>
            </div>

            <div class="mt-4 flex flex-wrap items-center gap-1.5">
              <UiButton
                v-if="inst.status !== 'running'"
                :disabled="busyKey !== null"
                variant="quiet"
                size="sm"
                class="h-8 px-2.5"
                @click="instanceAction(inst, 'start')"
              >
                <Play class="h-3 w-3" />
                启动
              </UiButton>
              <UiButton
                v-else
                :disabled="busyKey !== null"
                variant="quiet"
                size="sm"
                class="h-8 px-2.5"
                @click="instanceAction(inst, 'stop')"
              >
                <Square class="h-3 w-3" />
                停止
              </UiButton>
              <UiButton :disabled="busyKey !== null" variant="ghost" size="sm" class="h-8 px-2.5" @click="instanceAction(inst, 'restart')">
                <RefreshCw class="h-3 w-3" />
                重启
              </UiButton>
              <UiButton :disabled="busyKey !== null" variant="ghost" size="sm" class="h-8 px-2.5" @click="instanceAction(inst, 'check')">
                检查更新
              </UiButton>
              <UiButton :disabled="busyKey !== null" variant="ghost" size="sm" class="h-8 px-2.5" @click="instanceAction(inst, 'update')">
                <Download class="h-3 w-3" />
                更新
              </UiButton>
              <UiButton
                :disabled="busyKey !== null || !inst.hasPreviousVersion"
                variant="ghost"
                size="sm"
                class="h-8 px-2.5"
                @click="instanceAction(inst, 'rollback')"
              >
                <RotateCcw class="h-3 w-3" />
                回滚
              </UiButton>
              <UiButton :disabled="busyKey !== null" variant="ghost" size="sm" class="h-8 px-2.5" @click="viewLogs(inst)">
                <FileText class="h-3 w-3" />
                日志
              </UiButton>
              <button
                type="button"
                class="st-icon-btn st-icon-btn--danger ml-auto h-8 w-8"
                title="卸载实例"
                aria-label="卸载实例"
                @click="pendingDelete = inst"
              >
                <Trash2 class="h-3.5 w-3.5" />
              </button>
            </div>
          </div>
        </div>
        <div v-else class="mt-4">
          <EmptyState :icon="Boxes" title="尚未安装托管转换器" description="可从下方转换器目录一键安装 subconverter，或安装自定义适配器镜像 / 受管进程。" />
        </div>
      </section>

      <!-- Catalog -->
      <section id="converters-catalog" class="st-card p-4">
        <div class="flex flex-wrap items-center justify-between gap-3">
          <div class="st-card-head-main">
            <span class="st-head-icon st-head-icon--blue"><FlaskConical class="h-3.5 w-3.5" /></span>
            <h3 class="st-section-title">转换器目录</h3>
            <span class="st-pill">Docker 托管 / 受管进程 / Adapter 适配协议</span>
          </div>
          <UiButton @click="openInstall('subconverter', 'process')" variant="quiet" size="sm">
            <Plus class="h-3.5 w-3.5" />
            自定义 / 进程模式安装
          </UiButton>
        </div>
        <div class="st-auto-grid mt-4">
          <div v-for="entry in catalogEngines" :key="entry.id" class="st-card flex flex-col p-4">
            <div class="flex items-start justify-between gap-2">
              <div>
                <h4 class="font-display text-[0.95rem] font-semibold text-ink">{{ entry.name }}</h4>
                <p class="mono mt-0.5 text-[11px] text-ink-3">{{ entry.image || "需提供自定义镜像" }}</p>
              </div>
              <span class="st-pill">{{ entry.id }}</span>
            </div>
            <p class="mt-2 text-xs leading-relaxed text-ink-2">{{ entry.description }}</p>
            <p class="mt-3 rounded-field bg-soft px-3 py-2 text-[11px] leading-relaxed text-ink-2">
              {{ capabilitySummary(entry.targets, entry.features) }}
            </p>
            <div class="mt-3 flex flex-wrap gap-1.5">
              <span v-for="tag in entry.tags" :key="tag" class="st-pill">{{ tag }}</span>
              <span class="st-pill">端口 {{ entry.defaultPort }}</span>
              <span class="st-pill">{{ entry.protocol }} 协议</span>
            </div>
            <div class="mt-4 flex flex-wrap gap-2">
              <UiButton @click="openInstall(entry.id, 'docker')" variant="primary" size="sm">
                <Download class="h-3.5 w-3.5" />
                Docker 安装
              </UiButton>
              <UiButton @click="openInstall(entry.id, 'process')" variant="quiet" size="sm">
                进程模式安装
              </UiButton>
            </div>
          </div>
        </div>
        <div v-if="catalogWarnings.length > 0" class="mt-4 space-y-1.5">
          <p v-for="warning in catalogWarnings" :key="warning" class="rounded-field bg-warn-soft px-3 py-2 text-[11px] leading-relaxed text-warn">
            {{ warning }}
          </p>
        </div>
      </section>

      <!-- Routing rules -->
      <section id="converters-rules" class="st-card p-4">
        <div class="flex flex-wrap items-center justify-between gap-3">
          <div class="st-card-head-main">
            <span class="st-head-icon st-head-icon--blue"><Settings2 class="h-3.5 w-3.5" /></span>
            <h3 class="st-section-title">能力路由规则</h3>
            <span v-if="rulesDirty" class="st-pill st-pill--warn">未保存</span>
          </div>
          <div class="flex flex-wrap items-center gap-2">
            <span class="flex items-center gap-2 text-xs text-ink-2">
              <UiSwitch v-model="filterDraft" label="启用能力过滤" />
              启用能力过滤
            </span>
            <UiButton :disabled="savingRules || !rulesDirty" @click="saveRules" variant="primary" size="sm">
              <Save class="h-3.5 w-3.5" />
              保存规则
            </UiButton>
            <UiButton @click="addRule" variant="quiet" size="sm">
              <Plus class="h-3.5 w-3.5" />
              添加规则
            </UiButton>
          </div>
        </div>
        <p class="st-hint mt-2">
          开启能力过滤后，先按请求推导能力需求（格式、rename/filters 等查询特性），再按顺序匹配规则筛选后端；规则设置 requireFeatures 等严格约束时，未配置能力的后端默认被排除（可开启“允许未配置”）。关闭能力过滤则跳过能力与规则筛选，仅保留基础 target 声明约束。
        </p>

        <div v-if="ruleForms.length === 0" class="mt-4">
          <EmptyState
            :icon="Settings2"
            title="尚未配置路由规则"
            description="未命中规则时按请求 target 与后端能力画像进行基础过滤；添加规则可把特定格式/特性请求定向到更合适的后端。"
          />
        </div>

        <div v-else class="mt-4 space-y-4">
          <div v-for="(form, idx) in ruleForms" :key="form.id + ':' + idx" class="rounded-card border border-line bg-soft p-4">
            <div class="flex flex-wrap items-center gap-2">
              <span class="pill-index mono text-[11px] text-ink-3">#{{ idx + 1 }}</span>
              <input v-model="form.name" type="text" placeholder="规则名称" class="field !w-[220px] !py-1.5" />
              <input v-model="form.id" type="text" placeholder="规则 ID" class="field mono !w-[150px] !py-1.5 !text-[11px]" />
              <span class="flex items-center gap-2 text-xs text-ink-2">
                <UiSwitch v-model="form.enabled" label="启用规则" />
                启用
              </span>
              <span class="ml-auto flex items-center gap-1">
                <button type="button" class="st-icon-btn h-8 w-8" title="上移" aria-label="上移" :disabled="idx === 0" @click="moveRule(idx, -1)">
                  <ArrowUp class="h-3.5 w-3.5" />
                </button>
                <button type="button" class="st-icon-btn h-8 w-8" title="下移" aria-label="下移" :disabled="idx === ruleForms.length - 1" @click="moveRule(idx, 1)">
                  <ArrowDown class="h-3.5 w-3.5" />
                </button>
                <button type="button" class="st-icon-btn st-icon-btn--danger h-8 w-8" title="删除规则" aria-label="删除规则" @click="removeRule(idx)">
                  <Trash2 class="h-3.5 w-3.5" />
                </button>
              </span>
            </div>

            <div class="mt-4 grid grid-cols-1 gap-4 lg:grid-cols-2">
              <div class="space-y-3">
                <h4 class="st-rule-title">匹配条件（留空表示不限制）</h4>
                <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
                  <div>
                    <label class="st-label">目标格式 target（逗号分隔）</label>
                    <input v-model="form.targets" type="text" placeholder="clash, sing-box" class="field mono" />
                  </div>
                  <div>
                    <label class="st-label">路径前缀</label>
                    <input v-model="form.pathPrefix" type="text" placeholder="/sub" class="field mono" />
                  </div>
                  <div>
                    <label class="st-label">必须包含的查询参数（逗号分隔）</label>
                    <input v-model="form.queryKeys" type="text" placeholder="rename, emoji" class="field mono" />
                  </div>
                  <div>
                    <label class="st-label">订阅 ID 包含</label>
                    <input v-model="form.subIdContains" type="text" placeholder="留空不限制" class="field mono" />
                  </div>
                  <div>
                    <label class="st-label">订阅域名包含</label>
                    <input v-model="form.domainContains" type="text" placeholder="example.com" class="field mono" />
                  </div>
                  <div>
                    <label class="st-label">User-Agent 包含</label>
                    <input v-model="form.userAgentContains" type="text" placeholder="Clash" class="field mono" />
                  </div>
                </div>
                <div>
                  <label class="st-label">查询参数键值包含（每行一条 key=value）</label>
                  <textarea v-model="form.queryContainsText" rows="2" placeholder="rename=true" class="field mono !text-[11px]" />
                </div>
              </div>

              <div class="space-y-3">
                <h4 class="st-rule-title">动作约束（仅命中规则时生效）</h4>
                <div class="flex flex-wrap items-center gap-x-5 gap-y-2">
                  <span class="flex items-center gap-2 text-xs text-ink-2">
                    <UiSwitch v-model="form.requireTarget" label="严格要求 target 能力" />
                    严格要求 target 能力
                  </span>
                  <span class="flex items-center gap-2 text-xs text-ink-2">
                    <UiSwitch v-model="form.allowUnconfigured" label="允许未配置能力的后端" />
                    允许未配置能力的后端
                  </span>
                  <span class="flex items-center gap-2 text-xs text-ink-2">
                    <UiSwitch v-model="form.fallbackAny" label="无候选时退回基础候选" />
                    无候选时退回基础候选
                  </span>
                </div>
                <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
                  <div>
                    <label class="st-label">必需特性（逗号分隔）</label>
                    <input v-model="form.requireFeatures" type="text" placeholder="rename, filters" class="field mono" />
                  </div>
                  <div>
                    <label class="st-label">必需标签（逗号分隔）</label>
                    <input v-model="form.requiredTags" type="text" placeholder="东京, 高配" class="field mono" />
                  </div>
                </div>
                <div>
                  <label class="st-label">限定后端（不选表示不限制）</label>
                  <div class="flex flex-wrap gap-1.5">
                    <button
                      v-for="b in poolBackends"
                      :key="b.id"
                      type="button"
                      class="st-pill transition-colors"
                      :class="form.allowedBackends.includes(b.id) ? 'st-pill--accent' : ''"
                      @click="toggleAllowedBackend(form, b.id)"
                    >
                      {{ b.name }}{{ b.source === "managed" ? " · 托管" : "" }}
                    </button>
                    <span v-if="poolBackends.length === 0" class="st-hint">暂无后端</span>
                  </div>
                </div>
              </div>
            </div>
          </div>
        </div>
      </section>

      <!-- Simulator -->
      <section id="converters-simulate" class="st-card p-4">
        <div class="st-card-head-main">
          <span class="st-head-icon st-head-icon--blue"><Activity class="h-3.5 w-3.5" /></span>
          <h3 class="st-section-title">路由模拟器</h3>
          <span class="st-pill">不消耗真实分配状态</span>
        </div>
        <div class="mt-4 grid grid-cols-1 gap-4 sm:grid-cols-2 lg:grid-cols-3">
          <div>
            <label class="st-label">目标格式 target</label>
            <input v-model="simForm.target" type="text" class="field mono" />
          </div>
          <div>
            <label class="st-label">请求路径</label>
            <input v-model="simForm.path" type="text" class="field mono" />
          </div>
          <div>
            <label class="st-label">订阅 ID（可选）</label>
            <input v-model="simForm.subId" type="text" class="field mono" />
          </div>
          <div class="sm:col-span-2 lg:col-span-3">
            <label class="st-label">查询字符串 query（不含问号）</label>
            <input v-model="simForm.query" type="text" class="field mono" />
          </div>
          <div>
            <label class="st-label">订阅域名（可选）</label>
            <input v-model="simForm.domain" type="text" placeholder="example.com" class="field mono" />
          </div>
          <div>
            <label class="st-label">User-Agent（可选）</label>
            <input v-model="simForm.userAgent" type="text" placeholder="ClashforWindows/0.20.39" class="field" />
          </div>
          <div class="flex items-end">
            <UiButton :loading="simulating" @click="runSimulation" variant="primary" size="sm" block>
              <Play v-if="!simulating" class="h-3.5 w-3.5" />
              运行模拟
            </UiButton>
          </div>
        </div>

        <div v-if="simResult" class="mt-5 space-y-4 border-t border-line pt-4">
          <div class="grid grid-cols-1 gap-4 lg:grid-cols-2">
            <div class="rounded-card border border-line bg-soft p-4">
              <p class="st-rule-title">能力需求画像</p>
              <dl class="mt-2 space-y-1.5 text-xs">
                <div class="flex justify-between gap-3">
                  <dt class="text-ink-3">target</dt>
                  <dd class="mono text-ink">{{ simResult.demand.target || "—" }}</dd>
                </div>
                <div class="flex justify-between gap-3">
                  <dt class="text-ink-3">路径</dt>
                  <dd class="mono text-ink">{{ simResult.demand.path }}</dd>
                </div>
                <div class="flex justify-between gap-3">
                  <dt class="text-ink-3">查询参数</dt>
                  <dd class="mono text-right text-ink-2">{{ simResult.demand.queryKeys.join(", ") || "—" }}</dd>
                </div>
                <div>
                  <dt class="text-ink-3">推导特性</dt>
                  <dd class="mt-1 flex flex-wrap gap-1.5">
                    <span v-for="f in simResult.demand.derivedFeatures" :key="f" class="st-pill st-pill--accent">{{ f }}</span>
                    <span v-if="simResult.demand.derivedFeatures.length === 0" class="text-ink-3">无</span>
                  </dd>
                </div>
              </dl>
            </div>
            <div class="rounded-card border border-line bg-soft p-4">
              <p class="st-rule-title">决策结果</p>
              <dl class="mt-2 space-y-1.5 text-xs">
                <div class="flex justify-between gap-3">
                  <dt class="text-ink-3">命中规则</dt>
                  <dd class="text-right text-ink">
                    <template v-if="simResult.matchedRule">{{ simResult.matchedRule.name }} <span class="mono text-ink-3">({{ simResult.matchedRule.id }})</span></template>
                    <template v-else>未命中规则（按基础能力过滤）</template>
                  </dd>
                </div>
                <div v-if="simResult.matchedRule" class="flex justify-between gap-3">
                  <dt class="text-ink-3">规则降级</dt>
                  <dd>
                    <span class="st-pill" :class="simResult.ruleFallback ? 'st-pill--warn' : 'st-pill--ok'">
                      {{ simResult.ruleFallback ? "规则无候选，已按 fallbackAny 退回" : "规则候选有效" }}
                    </span>
                  </dd>
                </div>
                <div class="flex justify-between gap-3">
                  <dt class="text-ink-3">预计选中后端</dt>
                  <dd class="font-medium" :class="simResult.selectedBackendName ? 'text-ink' : 'text-danger'">
                    {{ simResult.selectedBackendName || "无可用后端" }}
                  </dd>
                </div>
              </dl>
            </div>
          </div>

          <div class="space-y-2">
            <p class="st-rule-title">后端候选（{{ simResult.candidates.length }}）</p>
            <div class="space-y-1.5">
              <div
                v-for="candidate in simResult.candidates"
                :key="candidate.backendId"
                class="rounded-field border border-line bg-soft px-3 py-2"
              >
                <div class="flex flex-wrap items-center gap-2">
                  <span class="font-medium text-ink">{{ candidate.name }}</span>
                  <span class="st-pill">{{ candidate.engine || "subconverter" }}</span>
                  <span v-if="candidate.eligible" class="st-pill st-pill--dot st-pill--ok">可用</span>
                  <span v-else class="st-pill st-pill--dot st-pill--danger">已排除</span>
                  <span v-if="simResult.selectedBackendId === candidate.backendId" class="st-pill st-pill--accent">预计选中</span>
                  <span class="mono ml-auto text-[10.5px] text-ink-3">
                    {{ candidate.capabilities.targets.length }} 格式 · {{ candidate.capabilities.features.length }} 特性
                  </span>
                </div>
                <p class="mt-1 text-[11px] leading-relaxed text-ink-3">
                  {{ capabilitySummary(candidate.capabilities.targets, candidate.capabilities.features, 6) }}
                </p>
                <ul v-if="candidate.reasons.length > 0" class="mt-1 space-y-0.5 text-[11px] text-ink-2">
                  <li v-for="(reason, rIdx) in candidate.reasons" :key="rIdx">· {{ reason }}</li>
                </ul>
              </div>
            </div>
          </div>
        </div>
      </section>

      <!-- Docker settings -->
      <section id="converters-docker" class="st-card p-4">
        <div class="st-card-head-main">
          <span class="st-head-icon st-head-icon--blue"><Server class="h-3.5 w-3.5" /></span>
          <h3 class="st-section-title">Docker 设置与受限访问</h3>
          <span class="st-pill" :class="converterSettings?.dockerConfigured ? 'st-pill--ok' : 'st-pill--warn'">
            {{ converterSettings?.dockerConfigured ? "已配置" : "未配置" }}
          </span>
        </div>
        <div class="mt-4 grid grid-cols-1 gap-4 lg:grid-cols-2">
          <div>
            <label class="st-label">Docker Engine HTTP API 地址</label>
            <input
              v-model="dockerForm.dockerApiUrl"
              type="text"
              placeholder="http://docker-socket-proxy:2375"
              class="field mono"
            />
            <p class="st-hint">
              推荐通过受限制的 docker-socket-proxy 暴露 API（仅允许容器/镜像/网络相关接口）。不支持直接填写 unix:// socket；环境变量 DOCKER_API_URL 可作为默认值。
            </p>
          </div>
          <div>
            <label class="st-label">容器网络（留空自动检测）</label>
            <input v-model="dockerForm.dockerNetwork" type="text" placeholder="留空则自动识别当前 subgate 所在 Docker 网络" class="field mono" />
            <p class="st-hint">新创建的托管容器会加入该网络，subgate 通过容器 IP 直连（绕过系统代理）。</p>
          </div>
        </div>
        <div class="mt-4 flex flex-wrap items-center gap-2">
          <UiButton :loading="savingSettings" @click="saveDockerSettings" variant="primary" size="sm">
            <Save v-if="!savingSettings" class="h-3.5 w-3.5" />
            保存 Docker 设置
          </UiButton>
          <UiButton :loading="testingSettings" @click="testDockerSettings" variant="quiet" size="sm">
            <Play v-if="!testingSettings" class="h-3.5 w-3.5" />
            测试连接
          </UiButton>
          <span v-if="converterSettings?.convertersDir" class="mono ml-auto text-[11px] text-ink-3">
            进程目录：{{ converterSettings.convertersDir }}
          </span>
        </div>
        <div v-if="testResult" class="mt-3 rounded-field px-3 py-2 text-[11px] leading-relaxed" :class="testResult.ok ? 'bg-ok-soft text-ok' : 'bg-danger-soft text-danger'">
          <template v-if="testResult.ok">
            Docker API 连接成功：API {{ testResult.apiVersion }}，解析网络 {{ testResult.resolvedNetwork }}
            <template v-if="testResult.networks && testResult.networks.length > 0">；可用网络：{{ testResult.networks.join("、") }}</template>
          </template>
          <template v-else>{{ testResult.error || "连接失败" }}</template>
        </div>
        <p class="mt-3 rounded-field bg-warn-soft px-3 py-2 text-[11px] leading-relaxed text-warn">
          安全提示：Docker API 具备宿主机容器管理权限。请只在内网通过受限 docker-socket-proxy 提供，切勿直接暴露到公网或不受信任网络。
        </p>
      </section>

      <!-- Weight suggestions -->
      <section id="converters-weights" class="st-card p-4">
        <div class="flex flex-wrap items-center justify-between gap-3">
          <div class="st-card-head-main">
            <span class="st-head-icon st-head-icon--blue"><Activity class="h-3.5 w-3.5" /></span>
            <h3 class="st-section-title">指标权重建议</h3>
            <span class="st-pill">仅建议 · 不自动修改权重</span>
          </div>
          <UiButton :disabled="loadingWeight" @click="refreshWeight" variant="quiet" size="sm">
            <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': loadingWeight }" />
            刷新建议
          </UiButton>
        </div>
        <div v-if="weight && weight.items.length > 0" class="mt-4 space-y-1.5">
          <div
            v-for="item in weight.items"
            :key="item.backendId"
            class="flex flex-wrap items-center gap-2 rounded-field border border-line bg-soft px-3 py-2 text-xs"
          >
            <span class="font-medium text-ink">{{ item.name }}</span>
            <span v-if="item.lowSample" class="st-pill st-pill--warn">样本不足</span>
            <span v-if="!item.enabled" class="st-pill">已停用</span>
            <span v-if="item.drain" class="st-pill">排空中</span>
            <span class="st-pill" :class="item.online ? 'st-pill--ok' : 'st-pill--danger'">{{ item.online ? "在线" : "离线" }}</span>
            <span class="mono text-ink-2">
              权重 {{ item.currentWeight }} → <strong class="text-ink">{{ item.suggestedWeight }}</strong>
            </span>
            <span class="text-ink-3">
              请求 {{ item.requests }} · 成功率 {{ Math.round((item.successRate || 0) * 100) }}% · 延迟 {{ item.ewmaLatencyMs ?? "—" }} ms
            </span>
            <span class="min-w-0 flex-1 text-[11px] text-ink-3">{{ item.rationale }}</span>
            <UiButton
              v-if="item.suggestedWeight !== item.currentWeight && item.enabled && !item.drain"
              :disabled="busyKey !== null"
              variant="quiet"
              size="sm"
              class="h-7 px-2.5"
              @click="applyWeight(item)"
            >
              应用建议权重
            </UiButton>
          </div>
        </div>
        <div v-else class="mt-4">
          <EmptyState :icon="Activity" title="暂无权重建议" description="后端产生请求样本后，将根据成功率、延迟与熔断状态计算建议权重。" />
        </div>
        <ul v-if="weight && weight.notes.length > 0" class="mt-3 space-y-1 text-[11px] text-ink-3">
          <li v-for="note in weight.notes" :key="note">· {{ note }}</li>
        </ul>
      </section>
    </template>

    <!-- Install dialog -->
    <UiDialog
      :open="installModal.open"
      :title="'安装转换器 · ' + (selectedCatalogEngine?.name ?? installModal.engine)"
      description="填写实例名称、驱动与运行参数，安装后自动启动并登记为托管后端"
      size="lg"
      @update:open="(value) => !value && (installModal.open = false)"
    >
      <form id="converter-install-form" class="space-y-4" @submit.prevent="submitInstall">
        <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
          <div>
            <label class="st-label">实例名称</label>
            <input v-model="installModal.name" type="text" placeholder="例如 subconverter-main" class="field mono" />
            <p class="st-hint">字母、数字、-、_，2–40 个字符</p>
          </div>
          <div>
            <label class="st-label">引擎 / 协议</label>
            <UiSelect
              :model-value="installModal.engine"
              :options="engineOptions"
              aria-label="转换器引擎"
              @update:model-value="(value) => { installModal.engine = value; applyEngineDefaults(value); }"
            />
          </div>
          <div>
            <label class="st-label">运行驱动</label>
            <UiSelect v-model="installModal.driver" :options="driverOptions" aria-label="运行驱动" />
          </div>
          <div>
            <label class="st-label">端口</label>
            <input v-model.number="installModal.port" type="number" min="1" max="65535" class="field mono" />
            <p class="st-hint">Docker 模式为容器内监听端口；进程模式为健康检查端口</p>
          </div>
        </div>

        <template v-if="installModal.driver === 'docker'">
          <div>
            <label class="st-label">镜像地址</label>
            <input v-model="installModal.image" type="text" placeholder="tindy2013/subconverter:latest" class="field mono" />
            <p class="st-hint">Docker 模式需先在上方 Docker 设置中配置可用的 Docker API，并确保镜像可被拉取。</p>
          </div>
        </template>
        <template v-else>
          <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
            <div>
              <label class="st-label">启动命令</label>
              <input v-model="installModal.command" type="text" placeholder="例如 bun /usr/local/bin/converter" class="field mono" />
              <p class="st-hint">留空则直接执行下载的二进制文件</p>
            </div>
            <div>
              <label class="st-label">二进制下载地址（可选）</label>
              <input v-model="installModal.binaryUrl" type="text" placeholder="https://example.com/converter-linux-arm64" class="field mono" />
            </div>
            <div>
              <label class="st-label">二进制 SHA256（可选）</label>
              <input v-model="installModal.binarySha256" type="text" placeholder="64 位十六进制" class="field mono !text-[11px]" />
            </div>
            <div>
              <label class="st-label">自定义健康检查地址（可选）</label>
              <input v-model="installModal.healthUrl" type="text" placeholder="默认 http://127.0.0.1:端口" class="field mono" />
            </div>
          </div>
          <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
            <div>
              <label class="st-label">命令参数（每行一个，{binary} 会替换为当前二进制路径）</label>
              <textarea v-model="installModal.argsText" rows="3" placeholder="{binary}" class="field mono !text-[11px]" />
            </div>
            <div>
              <label class="st-label">环境变量（每行 KEY=VALUE）</label>
              <textarea v-model="installModal.envText" rows="3" placeholder="TEST_PORT=25500" class="field mono !text-[11px]" />
            </div>
          </div>
        </template>

        <template v-if="installModal.engine === 'subconverter'">
          <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
            <div>
              <label class="st-label">能力格式 targets（逗号分隔，可选）</label>
              <input v-model="installModal.capTargets" type="text" placeholder="留空使用 subconverter 默认能力" class="field mono" />
            </div>
            <div>
              <label class="st-label">能力特性 features（逗号分隔，可选）</label>
              <input v-model="installModal.capFeatures" type="text" placeholder="rename, filters, emoji" class="field mono" />
            </div>
          </div>
          <p class="st-hint !mt-0">subconverter 默认能力会包含常用格式与查询特性；自定义留空会自动填充默认画像，安装后也可在后端页探测/修改。</p>
        </template>
        <p v-else class="st-hint !mt-0">
          Adapter 协议镜像需实现 POST /convert、GET /capabilities、GET /version 与 POST /action；安装时将自动探测能力画像并写入后端。
        </p>

        <div class="flex flex-wrap items-center gap-6 border-t border-line pt-4">
          <label class="flex items-center gap-2.5 text-xs text-ink-2">
            <UiSwitch v-model="installModal.autoUpdate" label="开启自动更新" />
            开启自动更新
          </label>
          <label class="flex items-center gap-2 text-xs text-ink-2">
            检查间隔
            <input v-model.number="installModal.updateIntervalSec" type="number" min="60" max="86400" class="field mono !w-[100px] !py-1.5" />
            秒
          </label>
        </div>

        <p v-if="installModal.error" class="rounded-field bg-danger-soft px-3 py-2 text-xs font-medium text-danger">
          {{ installModal.error }}
        </p>
      </form>
      <template #footer>
        <UiButton variant="quiet" size="sm" :disabled="installModal.submitting" @click="installModal.open = false">
          取消
        </UiButton>
        <UiButton type="submit" form="converter-install-form" variant="primary" size="sm" :loading="installModal.submitting">
          <Download v-if="!installModal.submitting" class="h-3.5 w-3.5" />
          {{ installModal.submitting ? "安装中..." : "安装并启动" }}
        </UiButton>
      </template>
    </UiDialog>

    <!-- Logs dialog -->
    <UiDialog
      :open="logsDialog.open"
      :title="logsDialog.title"
      description="最近 300 行输出"
      size="lg"
      @update:open="(value) => !value && (logsDialog.open = false)"
    >
      <div v-if="logsDialog.loading" class="flex items-center gap-2 text-xs text-ink-3">
        <span class="st-spinner" />
        正在加载日志...
      </div>
      <pre v-else class="st-code-block max-h-[420px] overflow-auto whitespace-pre-wrap break-all text-[11px]">{{ logsDialog.text }}</pre>
    </UiDialog>

    <ConfirmDialog
      :open="pendingDelete !== null"
      title="卸载转换器实例"
      :message="pendingDelete ? ('确认卸载实例「' + pendingDelete.name + '」吗？容器/进程会被停止并移除，对应的托管后端也会一并删除。') : ''"
      confirm-label="卸载实例"
      :loading="deleting"
      @update:open="(value) => !value && (pendingDelete = null)"
      @confirm="confirmDeleteInstance"
    />
  </div>
</template>
