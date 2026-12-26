<script setup lang="ts">
import { t } from "@shared/i18n";
import type {
  CatalogEngine,
  ConverterInstanceView,
  ConverterSettingsView,
  ConverterTaskDetail,
  ConverterTaskSummary,
  DockerNetworkDetail,
  WeightSuggestionItem,
  WeightSuggestionsResponse,
} from "@shared/types";
import {
  Activity,
  ArrowRight,
  Boxes,
  Check,
  ChevronDown,
  CircleX,
  Copy,
  Download,
  FileText,
  Play,
  PlugZap,
  Plus,
  RefreshCw,
  RotateCcw,
  Save,
  Server,
  Settings2,
  Square,
  Trash2,
} from "lucide-vue-next";
import { computed, nextTick, onBeforeUnmount, onMounted, reactive, ref, watch } from "vue";
import { api } from "../api";
import { branding } from "../branding";
import { copyToClipboard } from "../clipboard";
import { useCopyFeedback } from "../composables/useCopyFeedback";
import {
  dockerFormFromConfig,
  emptyDockerForm,
  engineImageRepositories,
  engineImageRepository,
  imageMatchesEngine,
  parseEnvTextChecked,
  resolveEngineImage,
  validateDockerForm,
  type DockerFormErrors,
  type DockerFormState,
} from "../converterDockerForm";
import {
  converterTaskActionLabel,
  converterTaskStatusClass,
  converterTaskStatusLabel,
  isConverterTaskActive,
} from "../converterTasks";
import { formatTime } from "../format";
import ConverterDockerFields from "./ConverterDockerFields.vue";
import ConverterTaskCenter from "./ConverterTaskCenter.vue";
import DockerSocketGuide from "./DockerSocketGuide.vue";
import ConfirmDialog from "./ui/ConfirmDialog.vue";
import EmptyState from "./ui/EmptyState.vue";
import UiButton from "./ui/UiButton.vue";
import UiCollapse from "./ui/UiCollapse.vue";
import UiDialog from "./ui/UiDialog.vue";
import UiPageLoading from "./ui/UiPageLoading.vue";
import UiSelect from "./ui/UiSelect.vue";
import UiSwitch from "./ui/UiSwitch.vue";
import UiTextarea from "./ui/UiTextarea.vue";

const emit = defineEmits<{
  notify: [msg: string, tone?: "ok" | "err"];
  refresh: [];
  dirtyChange: [dirty: boolean, count: number];
}>();

const { isCopied, markCopied, clearCopyFeedback } = useCopyFeedback();
const LOGS_COPY_KEY = "converters-logs";

const loading = ref(true);
const ready = ref(false);
const loadError = ref("");
const busyKey = ref<string | null>(null);

const catalogEngines = ref<CatalogEngine[]>([]);
const instances = ref<ConverterInstanceView[]>([]);
const converterSettings = ref<ConverterSettingsView | null>(null);
const dockerUsesLocalEndpoint = computed(() =>
  /^(unix:\/\/|npipe:)/i.test(converterSettings.value?.dockerApiUrl ?? ""),
);
const detectedDockerApiUrl = computed(() => converterSettings.value?.detectedDockerApiUrl ?? "");
const dockerEndpointSourceLabel = computed(() => {
  switch (converterSettings.value?.dockerApiUrlSource) {
    case "detected":
      return t("自动检测（本机 socket）");
    case "saved":
      return t("手动配置");
    case "env":
      return t("环境变量");
    default:
      return converterSettings.value?.dockerConfigured ? t("当前配置") : t("未配置");
  }
});
const weight = ref<WeightSuggestionsResponse | null>(null);
const loadingWeight = ref(false);
const dockerNetworks = ref<string[]>([]);
const dockerNetworkDetails = ref<DockerNetworkDetail[]>([]);
const dockerResolvedNetwork = ref("");
const loadingDockerNetworks = ref(false);
let dockerNetworkRequestSeq = 0;
const dockerNetworksError = ref("");
const dockerConnectionOk = ref(false);
const mountGuideOpen = ref(false);
const dockerConnected = computed(
  () =>
    Boolean(converterSettings.value?.dockerConfigured) &&
    dockerConnectionOk.value &&
    !dockerNetworksError.value,
);
const dockerGateLabel = computed(() => {
  if (loadingDockerNetworks.value) return t("正在检测 Docker 连接");
  if (converterSettings.value?.dockerConfigured) return t("Docker 未连接");
  return detectedDockerApiUrl.value ? t("Docker 未连接") : t("等待挂载 Docker socket");
});
const dockerGatePillClass = computed(() =>
  !loadingDockerNetworks.value && converterSettings.value?.dockerConfigured
    ? "st-pill--danger"
    : "st-pill--warn",
);

function fallbackEngine(): CatalogEngine {
  return {
  id: "subconverter",
  name: "subconverter",
  description:
    t("订阅转换引擎，内置 asdlokj1qpi23 社区增强版镜像，支持 Clash / Sing-box / Surge / QuanX 等格式与 anytls、mieru、hysteria2、tuic 等新协议。"),
  driver: "docker",
  engine: "subconverter",
  protocol: "subconverter",
  image: "asdlokj1qpi23/subconverter:latest",
  imageRepository: "asdlokj1qpi23/subconverter",
  imageRepositories: ["asdlokj1qpi23/subconverter"],
  images: [
    {
      id: "latest",
      label: t("社区增强版"),
      tag: "latest",
      image: "asdlokj1qpi23/subconverter:latest",
      description:
        t("社区增强版（v0.9.9 系列），支持 Sing-box / Clash Meta 与 anytls、mieru、hysteria2、tuic 等新协议；自定义镜像可使用 docker.1ms.run 等镜像前缀。"),
    },
  ],
  defaultPort: 25500,
  containerPort: 25500,
  healthPath: "/version",
  multiInstance: true,
  requiresImage: true,
  docsUrl: "https://hub.docker.com/r/asdlokj1qpi23/subconverter",
    tags: ["docker", t("内置推荐"), "subconverter"],
  };
}

const DRIVER_LABELS: Record<string, string> = {
  get docker() {
    return t("Docker 容器");
  },
  get process() {
    return t("受管进程（已移除）");
  },
};

function errMessage(err: unknown): string {
  return err instanceof Error ? err.message : t("未知错误");
}

function shortDigest(value: string): string {
  if (!value) return "—";
  const cleaned = value.replace(/^sha256:/, "");
  return cleaned.slice(0, 12);
}

function statusMeta(inst: ConverterInstanceView): { label: string; className: string } {
  if (inst.status === "running") return { label: t("运行中"), className: "st-pill--ok" };
  if (inst.status === "stopped") return { label: t("已停止"), className: "" };
  if (inst.status === "creating") return { label: t("创建中"), className: "st-pill--warn" };
  if (inst.status === "error") return { label: t("异常"), className: "st-pill--danger" };
  return { label: inst.status, className: "" };
}

function dockerConfigSummary(inst: ConverterInstanceView): string {
  const cfg = inst.dockerConfig;
  if (!cfg) return "";
  const parts: string[] = [];
  if (cfg.network) parts.push(t("网络 {network}", { network: cfg.network }));
  if (cfg.ipAddress) parts.push("IP " + cfg.ipAddress);
  if (cfg.mounts.length > 0) parts.push(t("挂载 {count}", { count: cfg.mounts.length }));
  if (cfg.ports.length > 0) parts.push(t("端口 {count}", { count: cfg.ports.length }));
  if (cfg.dns.length > 0) parts.push("DNS " + cfg.dns.length);
  if (cfg.extraHosts.length > 0) parts.push("Hosts " + cfg.extraHosts.length);
  if (cfg.restartPolicy && cfg.restartPolicy !== "no") parts.push(cfg.restartPolicy);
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

async function loadAll() {
  loading.value = true;
  loadError.value = "";
  try {
    const [catalogRes, listRes] = await Promise.all([api.converterCatalog(), api.converters()]);
    catalogEngines.value = catalogRes.engines;
    instances.value = listRes.items;
    const settings = listRes.settings;
    converterSettings.value = {
      dockerApiUrl: settings.dockerApiUrl,
      dockerNetwork: settings.dockerNetwork,
      dockerConfigured: settings.dockerConfigured,
      autoUpdateCheckIntervalSec: 0,
      dockerApiUrlSource: settings.dockerApiUrlSource,
      detectedDockerApiUrl: settings.detectedDockerApiUrl,
    };
    if (listRes.settings.dockerConfigured) {
      await loadDockerNetworks();
    } else {
      dockerNetworks.value = [];
      dockerNetworkDetails.value = [];
      dockerResolvedNetwork.value = "";
      dockerNetworksError.value = "";
    }
    if (dockerConnected.value) {
      await loadWeight();
    } else {
      weight.value = null;
    }
    ready.value = true;
  } catch (err) {
    loadError.value = errMessage(err);
    if (ready.value) {
      emit("notify", t("加载转换器数据失败：{reason}", { reason: loadError.value }), "err");
    }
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
// Operation tasks & live log console
// ---------------------------------------------------------------------------
const taskCenter = reactive({
  open: false,
  selectedId: null as number | null,
  tasks: [] as ConverterTaskSummary[],
  activeCount: 0,
  detail: null as ConverterTaskDetail | null,
  detailLoading: false,
});
let taskPollTimer: number | null = null;
let taskPolling = false;
let taskPollingDisposed = false;
let tasksInitialized = false;

const activeTaskList = computed(() => taskCenter.tasks.filter((task) => isConverterTaskActive(task)));
const primaryActiveTask = computed(() => activeTaskList.value[0] ?? null);
const runningInstances = computed(
  () => instances.value.filter((inst) => inst.status === "running").length,
);
const autoUpdateInstances = computed(
  () => instances.value.filter((inst) => inst.autoUpdate).length,
);

function activeTaskFor(instanceId: number | null | undefined): ConverterTaskSummary | null {
  if (instanceId == null) return null;
  return activeTaskList.value.find((task) => task.instanceId === instanceId) ?? null;
}

function isInstanceBusy(inst: ConverterInstanceView): boolean {
  return busyKey.value !== null || activeTaskFor(inst.id) !== null;
}

function hasActiveTaskAction(action: string): boolean {
  return activeTaskList.value.some((task) => task.action === action);
}

function rememberTask(task: ConverterTaskSummary) {
  const index = taskCenter.tasks.findIndex((item) => item.id === task.id);
  if (index >= 0) taskCenter.tasks.splice(index, 1, task);
  else taskCenter.tasks.unshift(task);
  taskCenter.activeCount = taskCenter.tasks.filter((item) => isConverterTaskActive(item)).length;
  taskCenter.selectedId = task.id;
}

function handleFinishedTasks(finished: ConverterTaskSummary[]) {
  let needsReload = false;
  for (const task of finished) {
    const ok = task.status === "success";
    const label = converterTaskActionLabel(task.action);
    emit(
      "notify",
      task.message || (ok ? t("{action}已完成", { action: label }) : t("{action}失败", { action: label })),
      ok ? "ok" : "err",
    );
    needsReload = true;
  }
  if (needsReload) {
    void loadAll();
    emit("refresh");
  }
}

async function fetchTaskList(silent = false) {
  try {
    const res = await api.converterTasks();
    const previous = new Map(taskCenter.tasks.map((task) => [task.id, task.status]));
    const finished: ConverterTaskSummary[] = [];
    if (tasksInitialized) {
      for (const task of res.tasks) {
        const before = previous.get(task.id);
        if (
          before &&
          isConverterTaskActive({ status: before }) &&
          !isConverterTaskActive(task)
        ) {
          finished.push(task);
        }
      }
    }
    taskCenter.tasks = res.tasks;
    taskCenter.activeCount = res.activeCount;
    if (!tasksInitialized) tasksInitialized = true;
    if (taskCenter.selectedId != null && !res.tasks.some((task) => task.id === taskCenter.selectedId)) {
      taskCenter.selectedId = res.tasks[0]?.id ?? null;
      taskCenter.detail = null;
    }
    if (finished.length > 0) handleFinishedTasks(finished);
  } catch {
    if (!silent) {
      // keep previous task list
    }
  }
}

async function fetchSelectedTask(showLoading = false) {
  const id = taskCenter.selectedId;
  if (id == null) {
    taskCenter.detail = null;
    taskCenter.detailLoading = false;
    return;
  }
  if (showLoading) taskCenter.detailLoading = true;
  try {
    const res = await api.converterTask(id);
    if (taskCenter.selectedId === id) taskCenter.detail = res.task;
  } catch {
    if (taskCenter.selectedId === id && showLoading) taskCenter.detail = null;
  } finally {
    if (taskCenter.selectedId === id) taskCenter.detailLoading = false;
  }
}

function shouldPollTasks() {
  return taskCenter.tasks.some((task) => isConverterTaskActive(task));
}

async function pollTasksTick() {
  if (taskPolling) return;
  if (document.hidden) {
    if (!taskPollingDisposed && shouldPollTasks()) scheduleTaskPolling(5000);
    return;
  }
  taskPolling = true;
  try {
    await fetchTaskList(true);
    await fetchSelectedTask(false);
  } finally {
    taskPolling = false;
  }
  if (!taskPollingDisposed && shouldPollTasks()) scheduleTaskPolling(1200);
}

function scheduleTaskPolling(delay = 1200) {
  if (taskPollingDisposed || taskPollTimer !== null || !shouldPollTasks()) return;
  taskPollTimer = window.setTimeout(() => {
    taskPollTimer = null;
    void pollTasksTick();
  }, delay);
}

async function refreshTaskCenter(manual = false) {
  if (manual) taskCenter.detailLoading = true;
  await fetchTaskList(false);
  await fetchSelectedTask(manual);
  if (manual) taskCenter.detailLoading = false;
  scheduleTaskPolling();
}

function openTaskCenter(taskId?: number | null) {
  if (taskId != null) {
    if (taskCenter.selectedId !== taskId) taskCenter.detail = null;
    taskCenter.selectedId = taskId;
  }
  taskCenter.open = true;
  void (async () => {
    await fetchTaskList(true);
    if (taskCenter.selectedId == null && taskCenter.tasks.length > 0) {
      taskCenter.selectedId = taskCenter.tasks[0]!.id;
    }
    await fetchSelectedTask(true);
    scheduleTaskPolling();
  })();
}

function handleVisibilityChange() {
  if (document.hidden || taskPollingDisposed || !shouldPollTasks()) return;
  if (taskPollTimer !== null) {
    window.clearTimeout(taskPollTimer);
    taskPollTimer = null;
  }
  scheduleTaskPolling(150);
}

function onTaskCenterOpenChange(open: boolean) {
  taskCenter.open = open;
  if (open) {
    void fetchTaskList(true);
    void fetchSelectedTask(true);
    scheduleTaskPolling();
  }
}

async function selectTask(taskId: number) {
  if (taskCenter.selectedId === taskId) return;
  taskCenter.selectedId = taskId;
  taskCenter.detail = null;
  await fetchSelectedTask(true);
}

async function startTrackedTask(task: ConverterTaskSummary) {
  rememberTask(task);
  taskCenter.open = true;
  taskCenter.detail = null;
  taskCenter.detailLoading = true;
  await fetchSelectedTask(true);
  scheduleTaskPolling(350);
}

async function initializeTasks() {
  await fetchTaskList(true);
  if (taskCenter.selectedId == null && taskCenter.tasks.length > 0) {
    taskCenter.selectedId = taskCenter.tasks[0]!.id;
  }
  scheduleTaskPolling();
}

// ---------------------------------------------------------------------------
// Docker settings
// ---------------------------------------------------------------------------
async function loadDockerNetworks() {
  const seq = ++dockerNetworkRequestSeq;
  loadingDockerNetworks.value = true;
  dockerNetworksError.value = "";
  try {
    const res = await api.converterDockerNetworks();
    if (seq !== dockerNetworkRequestSeq) return;
    dockerNetworks.value = res.ok ? (res.networks ?? []) : [];
    dockerNetworkDetails.value = res.ok ? (res.details ?? []) : [];
    dockerResolvedNetwork.value = res.ok ? (res.resolvedNetwork ?? "") : "";
    dockerConnectionOk.value = Boolean(res.ok);
    if (!res.ok) dockerNetworksError.value = res.error ?? t("无法读取 Docker 网络列表");
  } catch (err) {
    if (seq !== dockerNetworkRequestSeq) return;
    dockerNetworks.value = [];
    dockerNetworkDetails.value = [];
    dockerResolvedNetwork.value = "";
    dockerConnectionOk.value = false;
    dockerNetworksError.value = errMessage(err);
  } finally {
    if (seq === dockerNetworkRequestSeq) loadingDockerNetworks.value = false;
  }
}

// ---------------------------------------------------------------------------
// Install modal
// ---------------------------------------------------------------------------
const installModal = reactive({
  open: false,
  name: "",
  engine: "subconverter",
  imagePreset: "latest",
  customImage: "",
  port: 25500,
  envText: "",
  autoUpdate: false,
  updateIntervalSec: 3600,
  submitting: false,
  error: "",
});
const installDockerForm = reactive<DockerFormState>(emptyDockerForm());
const installErrors = reactive<DockerFormErrors>({});

const DOCKER_ERROR_KEYS = new Set(["network", "ipAddress", "restartPolicy", "mounts", "ports", "dns", "extraHosts"]);

function isDockerErrorKey(key: string): boolean {
  return DOCKER_ERROR_KEYS.has(key) || /^(mount|port)\.\d+\./.test(key);
}

function replaceErrors(target: DockerFormErrors, next: DockerFormErrors) {
  for (const key of Object.keys(target)) delete target[key];
  Object.assign(target, next);
}

function clearDockerErrors(target: DockerFormErrors) {
  for (const key of Object.keys(target)) {
    if (isDockerErrorKey(key)) delete target[key];
  }
}

async function scrollToFieldError(formId: string) {
  await nextTick();
  const form = document.getElementById(formId);
  if (!form) return;
  const target = form.querySelector<HTMLElement>(".st-field-invalid, .st-field-error");
  if (!target) return;
  target.scrollIntoView({ block: "center", behavior: "smooth" });
}

async function scrollFormToTop(formId: string) {
  await nextTick();
  const form = document.getElementById(formId);
  form?.closest<HTMLElement>(".st-dialog-body")?.scrollTo({ top: 0, behavior: "smooth" });
}

function serverFieldError(message: string, mode: "install" | "config"): string | null {
  if (mode === "install") {
    if (/实例名称|同名.*实例|实例.*已存在/.test(message)) return "name";
    if (/镜像/.test(message)) return "image";
    if (/环境变量/.test(message)) return "envText";
    if (/容器端口|端口需在/.test(message)) return "port";
  }
  if (/容器 IP|固定容器 IP|bridge 网络|子网/.test(message)) return "ipAddress";
  if (/DNS/.test(message)) return "dns";
  if (/额外 Hosts/.test(message)) return "extraHosts";
  if (/端口映射/.test(message)) return "ports";
  if (/挂载/.test(message)) return "mounts";
  if (/Docker 网络|网络名称|host 或 none/.test(message)) return "network";
  if (/重启策略/.test(message)) return "restartPolicy";
  return null;
}

const installEngines = computed(() =>
  catalogEngines.value.length > 0 ? catalogEngines.value : [fallbackEngine()],
);
const installEngineOptions = computed(() =>
  installEngines.value.map((entry) => ({ value: entry.id, label: entry.name })),
);
const selectedInstallEngine = computed(
  () =>
    installEngines.value.find((entry) => entry.id === installModal.engine) ??
    installEngines.value[0] ??
    fallbackEngine(),
);
const installImageOptions = computed(() => {
  const images = selectedInstallEngine.value.images ?? [];
  return [
    ...images.map((image) => ({
    value: image.id,
    label: t("{label}（{tag}）", { label: image.label, tag: image.tag }),
  })),
    { value: "custom", label: t("自定义镜像 / 标签") },
  ];
});
const installImageRepository = computed(() => engineImageRepository(selectedInstallEngine.value));
const installImageRepositories = computed(() =>
  engineImageRepositories(selectedInstallEngine.value),
);
const installResolvedImage = computed(() =>
  resolveEngineImage(selectedInstallEngine.value, installModal.imagePreset, installModal.customImage),
);

function applyEngineDefaults(engineId = installModal.engine) {
  const entry =
    installEngines.value.find((item) => item.id === engineId) ??
    installEngines.value[0] ??
    fallbackEngine();
  installModal.engine = entry.id;
  installModal.port = entry.defaultPort || 25500;
  installModal.imagePreset = entry.images?.[0]?.id ?? "latest";
  installModal.customImage = "";
}

function onInstallEngineChange(value: string) {
  installModal.engine = value;
  applyEngineDefaults(value);
  replaceErrors(installErrors, {});
  installModal.error = "";
}

function openInstall() {
  Object.assign(installModal, {
    open: true,
    name: "",
    engine: "subconverter",
    imagePreset: "latest",
    customImage: "",
    port: 25500,
    envText: "",
    autoUpdate: false,
    updateIntervalSec: 3600,
    submitting: false,
    error: "",
  });
  replaceErrors(installErrors, {});
  Object.assign(installDockerForm, emptyDockerForm());
  applyEngineDefaults("subconverter");
  void loadDockerNetworks();
}

watch(() => installModal.name, () => {
  delete installErrors.name;
  installModal.error = "";
});
watch(() => installModal.port, () => {
  delete installErrors.port;
  installModal.error = "";
});
watch([() => installModal.imagePreset, () => installModal.customImage], () => {
  delete installErrors.image;
  installModal.error = "";
});
watch(() => installModal.envText, () => {
  delete installErrors.envText;
  installModal.error = "";
});
watch([() => installModal.autoUpdate, () => installModal.updateIntervalSec], () => {
  delete installErrors.updateIntervalSec;
});
watch(
  installDockerForm,
  () => {
    clearDockerErrors(installErrors);
    installModal.error = "";
  },
  { deep: true },
);

async function submitInstall() {
  if (installModal.submitting) return;
  installModal.error = "";
  const errors: DockerFormErrors = {};
  const name = installModal.name.trim();
  if (!name) {
    errors.name = t("请输入实例名称");
  } else if (name.length < 2 || name.length > 40) {
    errors.name = t("实例名称需为 2–40 个字符");
  } else if (!/^[A-Za-z0-9][A-Za-z0-9_-]*$/.test(name)) {
    errors.name = t("实例名称仅允许字母、数字、连字符和下划线，且需以字母或数字开头");
  }
  const port = Number(installModal.port);
  if (!Number.isInteger(port) || port < 1 || port > 65535) {
    errors.port = t("容器端口需为 1–65535 的整数");
  }
  const resolvedImage = installResolvedImage.value.trim();
  if (!resolvedImage) {
    errors.image = installModal.imagePreset === "custom" ? t("请填写自定义镜像或标签") : t("请选择镜像");
  } else if (
    resolvedImage.length > 255 ||
    !/^[A-Za-z0-9._\-/@:]+$/.test(resolvedImage) ||
    resolvedImage.includes("..")
  ) {
    errors.image = t("镜像地址格式无效");
  } else if (!imageMatchesEngine(selectedInstallEngine.value, resolvedImage)) {
    errors.image = t("仅允许使用受支持的镜像仓库：{repos}", {
      repos: installImageRepositories.value.join(t("、")),
    });
  }
  const envResult = parseEnvTextChecked(installModal.envText);
  if (envResult.error) errors.envText = envResult.error;
  if (installModal.autoUpdate) {
    const interval = Number(installModal.updateIntervalSec);
    if (!Number.isInteger(interval) || interval < 60 || interval > 86400) {
      errors.updateIntervalSec = t("检查间隔需为 60–86400 秒");
    }
  }
  const dockerResult = validateDockerForm(installDockerForm);
  Object.assign(errors, dockerResult.errors);
  replaceErrors(installErrors, errors);
  if (Object.keys(errors).length > 0 || !dockerResult.config) {
    await scrollToFieldError("converter-install-form");
    return;
  }
  const payload: Record<string, unknown> = {
    name,
    engine: installModal.engine,
    driver: "docker",
    image: resolvedImage,
    port,
    env: envResult.env,
    dockerConfig: dockerResult.config,
    autoUpdate: installModal.autoUpdate,
    updateIntervalSec: installModal.autoUpdate ? Number(installModal.updateIntervalSec) : 3600,
  };
  installModal.submitting = true;
  try {
    const res = await api.installConverterAsync(payload as never);
    installModal.open = false;
    await startTrackedTask(res.task);
  } catch (err) {
    const message = errMessage(err);
    await reloadInstances();
    emit("refresh");
    const field = serverFieldError(message, "install");
    if (field) {
      installErrors[field] = message;
      await scrollToFieldError("converter-install-form");
    } else {
      installModal.error = message;
      await scrollFormToTop("converter-install-form");
    }
  } finally {
    installModal.submitting = false;
  }
}

// ---------------------------------------------------------------------------
// Instance actions
// ---------------------------------------------------------------------------
const pendingDelete = ref<ConverterInstanceView | null>(null);
const deleting = ref(false);
const logsDialog = reactive({
  open: false,
  title: "",
  text: "",
  loading: false,
  instanceId: null as number | null,
});

async function instanceAction(inst: ConverterInstanceView, action: string) {
  const key = inst.id + ":" + action;
  if (busyKey.value) return;
  busyKey.value = key;
  const labels: Record<string, string> = {
    start: t("启动"),
    stop: t("停止"),
    restart: t("重启"),
    check: t("检查更新"),
    update: t("更新"),
    rollback: t("回滚"),
  };
  try {
    let res;
    if (action === "start") res = await api.startConverterAsync(inst.id);
    else if (action === "stop") res = await api.stopConverterAsync(inst.id);
    else if (action === "restart") res = await api.restartConverterAsync(inst.id);
    else if (action === "check") res = await api.checkConverterUpdateAsync(inst.id);
    else if (action === "update") res = await api.updateConverterAsync(inst.id);
    else res = await api.rollbackConverterAsync(inst.id);
    await startTrackedTask(res.task);
  } catch (err) {
    emit(
      "notify",
      t("实例「{name}」{action}提交失败：{reason}", {
        name: inst.name,
        action: labels[action] ?? t("操作"),
        reason: errMessage(err),
      }),
      "err",
    );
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
    emit(
      "notify",
      inst.autoUpdate
        ? t("已关闭实例「{name}」的自动更新", { name: inst.name })
        : t("已开启实例「{name}」的自动更新", { name: inst.name }),
      "ok",
    );
    await reloadInstances();
  } catch (err) {
    emit("notify", t("修改自动更新失败：{reason}", { reason: errMessage(err) }), "err");
  } finally {
    busyKey.value = null;
  }
}

function onIntervalChange(inst: ConverterInstanceView, value: number | undefined) {
  void changeInterval(inst, value);
}

async function changeInterval(inst: ConverterInstanceView, value: number | undefined) {
  const raw = Number(value);
  const interval = Math.min(86400, Math.max(60, Math.round(raw || 3600)));
  if (interval === inst.updateIntervalSec) return;
  try {
    await api.patchConverter(inst.id, { updateIntervalSec: interval });
    emit("notify", t("已更新检查间隔为 {seconds} 秒", { seconds: interval }), "ok");
    await reloadInstances();
  } catch (err) {
    emit("notify", t("修改检查间隔失败：{reason}", { reason: errMessage(err) }), "err");
  }
}

async function loadLogs(instanceId: number) {
  logsDialog.loading = true;
  try {
    const res = await api.converterLogs(instanceId, 300);
    logsDialog.text = res.logs || t("（暂无日志输出）");
  } catch (err) {
    logsDialog.text = t("读取日志失败：{reason}", { reason: errMessage(err) });
  } finally {
    logsDialog.loading = false;
  }
}

function viewLogs(inst: ConverterInstanceView) {
  clearCopyFeedback();
  logsDialog.open = true;
  logsDialog.title = t("容器日志 · {name}", { name: inst.name });
  logsDialog.instanceId = inst.id;
  logsDialog.text = "";
  void loadLogs(inst.id);
}

function refreshLogs() {
  if (logsDialog.instanceId != null) void loadLogs(logsDialog.instanceId);
}

async function copyLogs() {
  if (!logsDialog.text) return;
  try {
    await copyToClipboard(logsDialog.text);
    markCopied(LOGS_COPY_KEY);
    emit("notify", t("日志已复制到剪贴板"), "ok");
  } catch {
    emit("notify", t("复制失败，请手动复制"), "err");
  }
}

async function confirmDeleteInstance() {
  const target = pendingDelete.value;
  if (!target || deleting.value) return;
  deleting.value = true;
  try {
    const res = await api.deleteConverterAsync(target.id);
    pendingDelete.value = null;
    await startTrackedTask(res.task);
  } catch (err) {
    emit("notify", t("卸载失败：{reason}", { reason: errMessage(err) }), "err");
  } finally {
    deleting.value = false;
  }
}

async function runAutoUpdate() {
  if (busyKey.value) return;
  busyKey.value = "auto-update";
  try {
    const res = await api.runConverterAutoUpdateAsync();
    await startTrackedTask(res.task);
  } catch (err) {
    emit("notify", t("执行自动更新检查失败：{reason}", { reason: errMessage(err) }), "err");
  } finally {
    busyKey.value = null;
  }
}

// ---------------------------------------------------------------------------
// Container config modal (Docker driver)
// ---------------------------------------------------------------------------
const configModal = reactive({
  open: false,
  id: 0,
  name: "",
  submitting: false,
  error: "",
});
const configDockerForm = reactive<DockerFormState>(emptyDockerForm());
const configErrors = reactive<DockerFormErrors>({});

watch(
  configDockerForm,
  () => {
    clearDockerErrors(configErrors);
    configModal.error = "";
  },
  { deep: true },
);

function openConfig(inst: ConverterInstanceView) {
  if (inst.driver !== "docker") return;
  configModal.open = true;
  configModal.id = inst.id;
  configModal.name = inst.name;
  configModal.submitting = false;
  configModal.error = "";
  replaceErrors(configErrors, {});
  Object.assign(configDockerForm, dockerFormFromConfig(inst.dockerConfig));
  void loadDockerNetworks();
}

async function submitConfig() {
  if (configModal.submitting) return;
  configModal.error = "";
  const result = validateDockerForm(configDockerForm);
  replaceErrors(configErrors, result.errors);
  if (!result.config) {
    await scrollToFieldError("converter-config-form");
    return;
  }
  configModal.submitting = true;
  try {
    const res = await api.patchConverterAsync(configModal.id, { dockerConfig: result.config });
    configModal.open = false;
    await startTrackedTask(res.task);
  } catch (err) {
    const message = errMessage(err);
    await reloadInstances();
    emit("refresh");
    const field = serverFieldError(message, "config");
    if (field) {
      configErrors[field] = message;
      await scrollToFieldError("converter-config-form");
    } else {
      configModal.error = message;
      await scrollFormToTop("converter-config-form");
    }
  } finally {
    configModal.submitting = false;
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
    emit(
      "notify",
      t("已将后端「{name}」权重调整为 {weight}", { name: item.name, weight: item.suggestedWeight }),
      "ok",
    );
    await loadWeight();
    emit("refresh");
  } catch (err) {
    emit("notify", t("应用权重建议失败：{reason}", { reason: errMessage(err) }), "err");
  } finally {
    busyKey.value = null;
  }
}

async function refreshWeight() {
  await loadWeight();
  emit("notify", t("已刷新权重建议"), "ok");
}

onMounted(() => {
  document.addEventListener("visibilitychange", handleVisibilityChange);
  void loadAll();
  void initializeTasks();
});

onBeforeUnmount(() => {
  taskPollingDisposed = true;
  document.removeEventListener("visibilitychange", handleVisibilityChange);
  if (taskPollTimer !== null) {
    window.clearTimeout(taskPollTimer);
    taskPollTimer = null;
  }
});
</script>

<template>
  <div class="st-page st-converters-page">
    <UiPageLoading v-if="!ready && !loadError" :label="t('正在加载转换器数据...')" />

    <div
      v-else-if="!ready"
      class="st-card flex flex-col items-center gap-3 px-5 py-14 text-center"
    >
      <p class="text-sm font-medium text-danger">{{ t("加载转换器数据失败：{error}", { error: loadError }) }}</p>
      <UiButton @click="loadAll" variant="quiet" size="sm">
        <RefreshCw class="h-3.5 w-3.5" />
        {{ t("重新加载") }}
      </UiButton>
    </div>

    <template v-else>
      <!-- Connected overview -->
      <div v-if="dockerConnected" class="st-conv-top">
        <section class="st-card st-stats-card" :aria-label="t('托管转换器概览指标')">
          <div class="st-stats-grid">
            <div class="st-stat-cell">
              <p class="st-stat-label">{{ t("托管实例") }}</p>
              <p class="st-stat-value">
                {{ runningInstances }} <span class="st-stat-value__unit">/ {{ instances.length }}</span>
              </p>
              <p class="st-stat-meta">{{ t("运行中 / 总计") }}</p>
            </div>
            <div class="st-stat-cell">
              <p class="st-stat-label">{{ t("自动更新") }}</p>
              <p class="st-stat-value">
                {{ autoUpdateInstances }} <span class="st-stat-value__unit">/ {{ instances.length }}</span>
              </p>
              <p class="st-stat-meta">{{ t("已开启") }}</p>
            </div>
            <div class="st-stat-cell">
              <p class="st-stat-label">{{ t("进行中任务") }}</p>
              <p class="st-stat-value">{{ activeTaskList.length }}</p>
              <p class="st-stat-meta">{{ t("安装 · 更新 · 回滚") }}</p>
            </div>
            <div class="st-stat-cell">
              <p class="st-stat-label">{{ t("默认网络") }}</p>
              <p class="st-stat-value st-stat-value--compact" :title="dockerResolvedNetwork">
                {{ dockerResolvedNetwork || t("自动识别") }}
              </p>
              <p class="st-stat-meta">{{ dockerEndpointSourceLabel }}</p>
            </div>
          </div>
        </section>
        <div class="st-conv-top-actions">
          <UiButton variant="quiet" size="sm" @click="openTaskCenter()">
            <RefreshCw v-if="activeTaskList.length > 0" class="h-3.5 w-3.5 animate-spin" />
            <Activity v-else class="h-3.5 w-3.5" />
            {{ t("操作记录") }}
            <span v-if="activeTaskList.length > 0" class="st-conv-task-badge">{{ activeTaskList.length }}</span>
          </UiButton>
          <UiButton :disabled="loading" @click="loadAll" variant="quiet" size="sm">
            <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': loading }" />
            {{ t("刷新") }}
          </UiButton>
          <UiButton @click="openInstall()" variant="primary" size="sm">
            <Plus class="h-3.5 w-3.5" />
            {{ t("安装转换器") }}
          </UiButton>
        </div>
      </div>

      <!-- Docker connection gate -->
      <section
        v-if="!dockerConnected"
        id="converters-docker-gate"
        class="st-card st-settings-section"
      >
        <header class="st-settings-section-head">
          <div class="st-card-head-main">
            <span class="st-head-icon st-head-icon--amber"><PlugZap class="h-3.5 w-3.5" /></span>
            <div class="min-w-0">
              <div class="flex flex-wrap items-center gap-2">
                <h3>{{ t("连接 Docker") }}</h3>
                <el-tag class="st-pill st-pill--dot" :class="dockerGatePillClass">
                  {{ dockerGateLabel }}
                </el-tag>
              </div>
              <p class="st-card-meta">
                {{ t("托管转换器依赖 Docker Engine，挂载 socket 后 {name} 会自动连接。", { name: branding.name }) }}
              </p>
            </div>
          </div>
          <UiButton
            variant="quiet"
            size="sm"
            :disabled="loading || loadingDockerNetworks"
            @click="loadAll"
          >
            <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': loading || loadingDockerNetworks }" />
            {{ t("重新检测") }}
          </UiButton>
        </header>
        <div class="st-settings-section-body space-y-4">
          <div class="st-docker-gate-steps">
            <div class="st-docker-gate-step">
              <span class="st-docker-gate-step-no">1</span>
              <div class="min-w-0 flex-1">
                <p class="st-docker-gate-step-title">{{ t("挂载 socket") }}</p>
                <p class="st-docker-gate-step-desc"><span class="mono">/var/run/docker.sock</span></p>
              </div>
            </div>
            <span class="st-docker-gate-arrow" aria-hidden="true"><ArrowRight class="h-3.5 w-3.5" /></span>
            <div class="st-docker-gate-step">
              <span class="st-docker-gate-step-no">2</span>
              <div class="min-w-0 flex-1">
                <p class="st-docker-gate-step-title">{{ t("重启容器") }}</p>
                <p v-if="detectedDockerApiUrl" class="st-docker-gate-step-desc">
                  {{ t("已检测到") }} <span class="mono text-ink">{{ detectedDockerApiUrl }}</span>
                </p>
                <p v-else-if="converterSettings?.dockerConfigured" class="st-docker-gate-step-desc">
                  <span class="mono text-ink">{{ converterSettings.dockerApiUrl }}</span>
                </p>
                <p v-else class="st-docker-gate-step-desc">{{ t("自动检测并识别默认网络") }}</p>
              </div>
            </div>
            <span class="st-docker-gate-arrow" aria-hidden="true"><ArrowRight class="h-3.5 w-3.5" /></span>
            <div class="st-docker-gate-step">
              <span class="st-docker-gate-step-no">3</span>
              <div class="min-w-0 flex-1">
                <p class="st-docker-gate-step-title">{{ t("安装实例") }}</p>
                <p class="st-docker-gate-step-desc">{{ t("一键部署并登记为后端") }}</p>
              </div>
            </div>
          </div>

          <DockerSocketGuide embedded />

          <div v-if="dockerNetworksError" class="st-docker-result st-docker-result--error" role="alert">
            <CircleX class="h-4 w-4 shrink-0" />
            <div class="min-w-0">
              <p class="st-docker-result-title">{{ t("Docker 连接失败") }}</p>
              <p class="st-docker-result-desc break-words">{{ dockerNetworksError }}</p>
            </div>
          </div>
        </div>
      </section>

      <!-- Instances -->
      <section v-if="dockerConnected" id="converters-instances" class="st-flat-section">
        <header class="st-flat-section-head">
          <div class="st-card-head-main">
            <span class="st-head-icon st-head-icon--teal"><Server class="h-3.5 w-3.5" /></span>
            <div class="min-w-0">
              <div class="flex flex-wrap items-center gap-2">
                <h3 class="st-section-title">{{ t("托管实例") }}</h3>
                <el-tag class="st-pill">{{ instances.length }}</el-tag>
              </div>
              <p class="st-card-meta">{{ t("自动同步至后端池") }}</p>
            </div>
          </div>
          <UiButton
            :disabled="instances.length === 0 || busyKey !== null || hasActiveTaskAction('auto-update')"
            variant="quiet"
            size="sm"
            @click="runAutoUpdate"
          >
            <Download class="h-3.5 w-3.5" />
            {{ busyKey === "auto-update" ? t("提交中") : t("检查自动更新") }}
          </UiButton>
        </header>

        <div v-if="primaryActiveTask" class="st-conv-active-strip !mt-0">
          <span class="st-conv-active-icon"><RefreshCw class="h-3.5 w-3.5 animate-spin" /></span>
          <div class="min-w-0 flex-1">
            <p class="st-conv-active-title">
              {{ converterTaskActionLabel(primaryActiveTask.action) }} · {{ primaryActiveTask.instanceName }}
              <span class="st-conv-active-stage" :class="converterTaskStatusClass(primaryActiveTask.status)">
                {{ converterTaskStatusLabel(primaryActiveTask.status) }} · {{ primaryActiveTask.stageLabel }}
              </span>
            </p>
            <p class="st-conv-active-desc">
              {{ primaryActiveTask.message }}
              <span v-if="activeTaskList.length > 1"> · {{ t("另有 {count} 个任务", { count: activeTaskList.length - 1 }) }}</span>
            </p>
          </div>
          <UiButton variant="quiet" size="sm" @click="openTaskCenter(primaryActiveTask.id)">
            <FileText class="h-3.5 w-3.5" />
            {{ t("查看日志") }}
          </UiButton>
        </div>

        <div v-if="instances.length > 0" class="st-auto-grid">
          <div v-for="inst in instances" :key="inst.id" class="st-card st-backend-card flex flex-col p-4">
            <div class="flex items-start justify-between gap-3">
              <div class="flex min-w-0 items-center gap-2.5">
                <span class="st-head-icon st-head-icon--teal"><Server class="h-3.5 w-3.5" /></span>
                <div class="min-w-0">
                  <h3 class="truncate font-display text-[0.98rem] font-semibold text-ink">{{ inst.name }}</h3>
                  <p class="mono mt-0.5 truncate text-[11px] text-ink-3" :title="inst.url">{{ inst.url || t("未登记后端地址") }}</p>
                </div>
              </div>
              <el-tag class="st-pill st-pill--dot shrink-0" :class="statusMeta(inst).className">
                {{ statusMeta(inst).label }}
              </el-tag>
            </div>

            <div class="mt-2.5 flex flex-wrap items-center gap-1.5">
              <el-tag class="st-pill">subconverter</el-tag>
              <el-tag v-if="inst.driver !== 'docker'" class="st-pill st-pill--warn">{{ DRIVER_LABELS[inst.driver] ?? inst.driver }}</el-tag>
              <el-tag v-if="inst.autoUpdate" class="st-pill st-pill--accent">{{ t("自动更新") }}</el-tag>
              <el-tag v-if="inst.hasPreviousVersion" class="st-pill">{{ t("可回滚") }}</el-tag>
            </div>

            <dl class="mt-3 grid grid-cols-2 gap-x-3 gap-y-2 rounded-field border border-line bg-soft px-3 py-2.5 text-[11px] text-ink-3">
              <div class="min-w-0">
                <dt>{{ t("镜像") }}</dt>
                <dd class="mono mt-0.5 truncate text-ink-2" :title="inst.image">{{ inst.image || "—" }}</dd>
              </div>
              <div class="min-w-0">
                <dt>{{ t("版本摘要") }}</dt>
                <dd class="mono mt-0.5 text-ink-2" :title="inst.currentDigest">{{ shortDigest(inst.currentDigest || inst.imageId) }}</dd>
              </div>
              <div>
                <dt>{{ t("端口 / 后端") }}</dt>
                <dd class="mono mt-0.5 text-ink-2">{{ inst.port }} · {{ inst.backendId ? ("#" + inst.backendId) : t("未登记") }}</dd>
              </div>
              <div class="min-w-0">
                <dt>{{ t("最近检查") }}</dt>
                <dd class="mt-0.5 truncate text-ink-2">{{ inst.lastCheckedAt ? formatTime(inst.lastCheckedAt) : t("尚未检查") }}</dd>
              </div>
            </dl>

            <p
              v-if="inst.driver === 'docker' && dockerConfigSummary(inst)"
              class="mt-2 truncate text-[11px] text-ink-3"
              :title="dockerConfigSummary(inst)"
            >
              {{ dockerConfigSummary(inst) }}
            </p>

            <div v-if="activeTaskFor(inst.id)" class="st-conv-card-task">
              <span class="st-conv-card-task-icon" :class="converterTaskStatusClass(activeTaskFor(inst.id)?.status ?? '')">
                <RefreshCw class="h-3 w-3 animate-spin" />
              </span>
              <div class="min-w-0 flex-1">
                <p class="st-conv-card-task-title">
                  {{ converterTaskActionLabel(activeTaskFor(inst.id)?.action ?? "") }}
                  <span>· {{ activeTaskFor(inst.id)?.stageLabel }}</span>
                </p>
                <p class="st-conv-card-task-desc">{{ activeTaskFor(inst.id)?.message }}</p>
              </div>
              <el-button
                link
                type="primary"
                class="st-conv-card-task-link"
                @click="openTaskCenter(activeTaskFor(inst.id)?.id)"
              >
                {{ t("查看日志") }}
              </el-button>
            </div>

            <p
              v-if="inst.lastError"
              class="mt-2 line-clamp-2 rounded-field bg-danger-soft px-2.5 py-1.5 text-[11px] leading-relaxed break-all text-danger"
              :title="inst.lastError"
            >
              {{ inst.lastError }}
            </p>

            <p
              v-if="inst.driver !== 'docker'"
              class="mt-2 rounded-field bg-warn-soft px-2.5 py-1.5 text-[11px] leading-relaxed text-warn"
            >
              {{ t("受管进程模式已停用，请卸载后改用 Docker 重装。") }}
            </p>

            <div class="mt-auto pt-3">
              <div
                v-if="inst.driver === 'docker'"
                class="st-conv-schedule flex flex-wrap items-center justify-between gap-2 border-t border-line pt-2.5 text-[11.5px] text-ink-3"
              >
                <span class="flex items-center gap-2">
                  <UiSwitch
                    :model-value="inst.autoUpdate"
                    :disabled="isInstanceBusy(inst)"
                    :label="inst.autoUpdate ? t('关闭自动更新') : t('开启自动更新')"
                    @update:model-value="toggleAutoUpdate(inst)"
                  />
                  {{ t("自动更新") }}
                </span>
                <label v-if="inst.autoUpdate" class="st-interval-field flex items-center gap-1.5 whitespace-nowrap">
                  {{ t("间隔") }}
                  <el-input-number
                    :model-value="inst.updateIntervalSec"
                    :aria-label="t('自动更新检查间隔（秒）')"
                    :min="60"
                    :max="86400"
                    class="st-el-number st-el-number--inline mono"
                    :disabled="isInstanceBusy(inst)"
                    @change="onIntervalChange(inst, $event)"
                  />
                  {{ t("秒") }}
                </label>
              </div>

              <div class="st-conv-actions mt-2.5 flex flex-wrap items-center gap-1.5">
                <template v-if="inst.driver === 'docker'">
                  <UiButton
                    v-if="inst.status !== 'running'"
                    :disabled="isInstanceBusy(inst)"
                    variant="quiet"
                    size="sm"
                    class="h-8 px-2.5"
                    @click="instanceAction(inst, 'start')"
                  >
                    <Play class="h-3 w-3" />
                    {{ t("启动") }}
                  </UiButton>
                  <UiButton
                    v-else
                    :disabled="isInstanceBusy(inst)"
                    variant="quiet"
                    size="sm"
                    class="h-8 px-2.5"
                    @click="instanceAction(inst, 'stop')"
                  >
                    <Square class="h-3 w-3" />
                    {{ t("停止") }}
                  </UiButton>
                  <UiButton :disabled="isInstanceBusy(inst)" variant="ghost" size="sm" class="h-8 px-2.5" @click="instanceAction(inst, 'restart')">
                    <RefreshCw class="h-3 w-3" />
                    {{ t("重启") }}
                  </UiButton>
                  <UiButton :disabled="isInstanceBusy(inst)" variant="ghost" size="sm" class="h-8 px-2.5" @click="instanceAction(inst, 'check')">
                    {{ t("查更新") }}
                  </UiButton>
                  <UiButton :disabled="isInstanceBusy(inst)" variant="ghost" size="sm" class="h-8 px-2.5" @click="instanceAction(inst, 'update')">
                    <Download class="h-3 w-3" />
                    {{ t("更新") }}
                  </UiButton>
                  <UiButton
                    v-if="inst.hasPreviousVersion"
                    :disabled="isInstanceBusy(inst)"
                    variant="ghost"
                    size="sm"
                    class="h-8 px-2.5"
                    @click="instanceAction(inst, 'rollback')"
                  >
                    <RotateCcw class="h-3 w-3" />
                    {{ t("回滚") }}
                  </UiButton>
                  <UiButton :disabled="busyKey !== null" variant="ghost" size="sm" class="h-8 px-2.5" @click="viewLogs(inst)">
                    <FileText class="h-3 w-3" />
                    {{ t("日志") }}
                  </UiButton>
                  <UiButton
                    :disabled="isInstanceBusy(inst)"
                    variant="ghost"
                    size="sm"
                    class="h-8 px-2.5"
                    @click="openConfig(inst)"
                  >
                    <Settings2 class="h-3 w-3" />
                    {{ t("配置") }}
                  </UiButton>
                </template>
                <UiButton
                  variant="danger-quiet"
                  size="sm"
                  class="ml-auto h-8 px-2.5"
                  :title="t('卸载实例')"
                  :aria-label="t('卸载实例')"
                  :disabled="isInstanceBusy(inst)"
                  @click="pendingDelete = inst"
                >
                  <Trash2 class="h-3.5 w-3.5" />
                  <span>{{ t("卸载") }}</span>
                </UiButton>
              </div>
            </div>
          </div>
        </div>
        <div v-else class="st-card">
          <EmptyState
            :icon="Boxes"
            :title="hasActiveTaskAction('install') ? t('正在安装转换器') : t('尚未安装转换器')"
            :description="
              hasActiveTaskAction('install')
                ? t('请在「操作记录」中查看安装进度与日志。')
                : t('安装后会自动启动并同步到后端池。')
            "
          >
            <template #action>
              <UiButton variant="primary" size="sm" @click="openInstall()">
                <Plus class="h-3.5 w-3.5" />
                {{ t("安装转换器") }}
              </UiButton>
            </template>
          </EmptyState>
        </div>
      </section>

      <!-- Weight suggestions -->
      <section
        v-if="dockerConnected"
        id="converters-weights"
        class="st-card st-settings-section"
      >
        <header class="st-settings-section-head">
          <div class="st-card-head-main">
            <span class="st-head-icon st-head-icon--amber"><Activity class="h-3.5 w-3.5" /></span>
            <div class="flex flex-wrap items-center gap-2">
              <h3>{{ t("权重建议") }}</h3>
              <el-tag class="st-pill">{{ t("仅供参考") }}</el-tag>
            </div>
          </div>
          <UiButton :disabled="loadingWeight" @click="refreshWeight" variant="quiet" size="sm">
            <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': loadingWeight }" />
            {{ t("刷新建议") }}
          </UiButton>
        </header>
        <div class="st-settings-section-body">
          <div v-if="weight && weight.items.length > 0" class="st-auto-grid">
            <div
              v-for="item in weight.items"
              :key="item.backendId"
              class="flex flex-col rounded-card border border-line bg-surface px-3.5 py-3 text-xs"
            >
              <div class="flex flex-wrap items-center gap-1.5">
                <span class="font-medium text-ink">{{ item.name }}</span>
                <el-tag v-if="item.lowSample" class="st-pill st-pill--warn">{{ t("样本不足") }}</el-tag>
                <el-tag v-if="!item.enabled" class="st-pill">{{ t("已停用") }}</el-tag>
                <el-tag v-if="item.drain" class="st-pill">{{ t("暂停接新请求") }}</el-tag>
                <el-tag class="st-pill" :class="item.online ? 'st-pill--ok' : 'st-pill--danger'">
                  {{ item.online ? t("在线") : t("离线") }}
                </el-tag>
                <span class="mono ml-auto text-ink-2">
                  {{ item.currentWeight }} → <strong class="text-ink">{{ item.suggestedWeight }}</strong>
                </span>
              </div>
              <p class="mt-1.5 text-[11px] text-ink-3">
                {{ t("请求 {requests} · 成功率 {rate}% · 延迟 {latency} ms", { requests: item.requests, rate: Math.round((item.successRate || 0) * 100), latency: item.ewmaLatencyMs ?? "—" }) }}
              </p>
              <div class="mt-auto flex items-center justify-between gap-2 pt-2">
                <span class="min-w-0 flex-1 text-[11px] leading-relaxed text-ink-3">{{ item.rationale }}</span>
                <UiButton
                  v-if="item.suggestedWeight !== item.currentWeight && item.enabled && !item.drain"
                  :disabled="busyKey !== null"
                  variant="quiet"
                  size="sm"
                  class="h-7 shrink-0 px-2.5"
                  @click="applyWeight(item)"
                >
                  {{ t("应用") }}
                </UiButton>
              </div>
            </div>
          </div>
          <EmptyState v-else :icon="Activity" :title="t('暂无权重建议')" :description="t('积累请求样本后按成功率与延迟计算。')" />
          <p v-if="weight && weight.notes.length > 0" class="st-hint mt-3">
            {{ weight.notes.join(" · ") }}
          </p>
        </div>
      </section>

      <!-- Docker environment -->
      <section
        v-if="dockerConnected"
        id="converters-docker"
        class="st-card st-settings-section"
      >
        <header class="st-settings-section-head">
          <div class="st-card-head-main">
            <span class="st-head-icon st-head-icon--teal">
              <Server class="h-3.5 w-3.5" />
            </span>
            <div class="flex flex-wrap items-center gap-2">
              <h3>{{ t("Docker 环境") }}</h3>
              <el-tag class="st-pill st-pill--dot st-pill--ok">
                {{ dockerUsesLocalEndpoint ? t("本机已连接") : t("已连接") }}
              </el-tag>
            </div>
          </div>
          <div class="flex flex-wrap items-center gap-2">
            <UiButton variant="ghost" size="sm" @click="mountGuideOpen = !mountGuideOpen">
              <ChevronDown
                class="h-3.5 w-3.5 transition-transform duration-200"
                :class="{ 'rotate-180': mountGuideOpen }"
              />
              {{ t("挂载参考") }}
            </UiButton>
            <UiButton :loading="loading" :disabled="loading || loadingDockerNetworks" @click="loadAll" variant="quiet" size="sm">
              <RefreshCw v-if="!loading" class="h-3.5 w-3.5" :class="{ 'animate-spin': loadingDockerNetworks }" />
              {{ t("重新检测") }}
            </UiButton>
          </div>
        </header>
        <div class="st-settings-section-body">
          <div class="grid grid-cols-1 gap-3 lg:grid-cols-2">
            <div class="st-settings-block rounded-card border border-line bg-soft px-3.5 py-3">
              <div class="flex flex-wrap items-center justify-between gap-2">
                <span class="st-label !mb-0">{{ t("连接地址") }}</span>
                <el-tag class="st-pill st-pill--ok">{{ dockerEndpointSourceLabel }}</el-tag>
              </div>
              <code class="mono mt-1.5 block break-all text-[12px] text-ink">{{ converterSettings?.dockerApiUrl || t("未检测到 Docker socket") }}</code>
            </div>
            <div class="st-settings-block rounded-card border border-line bg-soft px-3.5 py-3">
              <div class="flex flex-wrap items-center justify-between gap-2">
                <span class="st-label !mb-0">{{ t("默认网络") }}</span>
                <el-tag class="st-pill st-pill--ok">{{ t("自动识别") }}</el-tag>
              </div>
              <p class="mono mt-1.5 text-[12px] text-ink">{{ dockerResolvedNetwork || t("未检测到网络") }}</p>
            </div>
          </div>
          <UiCollapse :open="mountGuideOpen">
            <div class="pt-3">
              <DockerSocketGuide compact />
            </div>
          </UiCollapse>
        </div>
      </section>
    </template>

    <!-- Install dialog -->
    <UiDialog
      :open="installModal.open"
      :title="t('安装转换器')"
      :description="t('选择镜像与网络，完成后自动启动并登记为托管后端')"
      size="lg"
      @update:open="(value) => !value && (installModal.open = false)"
    >
      <form id="converter-install-form" class="st-install-form" @submit.prevent="submitInstall">
        <el-alert
          v-if="installModal.error"
          :title="installModal.error"
          type="error"
          :closable="false"
          show-icon
          class="st-el-alert"
        />
        <section class="st-form-section st-form-section--blue">
          <header class="st-form-section-head">
            <span class="st-form-section-icon"><Boxes class="h-3.5 w-3.5" /></span>
            <div class="st-form-section-copy">
              <h3 class="st-form-section-title">{{ t("1. 转换器与镜像") }}</h3>
              <p class="st-form-section-desc">{{ t("选择引擎与镜像版本，支持受支持仓库的自定义标签") }}</p>
            </div>
          </header>
          <div class="st-form-section-body">
            <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
              <div>
                <label class="st-label st-label--required">{{ t("转换器") }}</label>
                <UiSelect
                  :model-value="installModal.engine"
                  :options="installEngineOptions"
                  :aria-label="t('转换器类型')"
                  @update:model-value="onInstallEngineChange"
                />
                <p class="st-hint">{{ selectedInstallEngine.description }}</p>
              </div>
              <div>
                <label class="st-label st-label--required">{{ t("镜像") }}</label>
                <UiSelect
                  v-model="installModal.imagePreset"
                  :options="installImageOptions"
                  :aria-label="t('镜像版本')"
                  :class="{ 'st-field-invalid': installModal.imagePreset !== 'custom' && Boolean(installErrors.image) }"
                  :aria-invalid="installModal.imagePreset !== 'custom' && Boolean(installErrors.image)"
                />
                <p v-if="installErrors.image && installModal.imagePreset !== 'custom'" class="st-field-error" role="alert">
                  {{ installErrors.image }}
                </p>
                <p v-else class="st-hint">
                  {{ t("实际镜像：") }}<span class="mono break-words text-ink-2">{{ installResolvedImage || "—" }}</span>
                </p>
              </div>
            </div>

            <div v-if="installModal.imagePreset === 'custom'">
              <label class="st-label st-label--required">{{ t("自定义镜像 / 标签") }}</label>
              <el-input
                v-model="installModal.customImage"
                :aria-label="t('自定义镜像或标签')"
                :placeholder="t('输入标签或镜像地址（如 docker.1ms.run/asdlokj1qpi23/subconverter:latest）')"
                class="mono"
                :class="{ 'st-field-invalid': Boolean(installErrors.image) }"
                :aria-invalid="Boolean(installErrors.image)"
              />
              <p v-if="installErrors.image" class="st-field-error" role="alert">{{ installErrors.image }}</p>
              <p v-else class="st-hint">
                {{ t("输入纯标签会自动补全为") }} <span class="mono">{{ installImageRepository }}</span>{{ t("；仅允许使用受支持的镜像仓库") }}
                <span class="mono">{{ installImageRepositories.join(t("、")) }}</span>{{ t("（允许镜像前缀，如") }}
                <span class="mono">docker.1ms.run/...</span>{{ t("），其他镜像会被拒绝。") }}
              </p>
            </div>
          </div>
        </section>

        <section class="st-form-section st-form-section--teal">
          <header class="st-form-section-head">
            <span class="st-form-section-icon"><Server class="h-3.5 w-3.5" /></span>
            <div class="st-form-section-copy">
              <h3 class="st-form-section-title">{{ t("2. 实例与端口") }}</h3>
              <p class="st-form-section-desc">{{ t("设置实例名称与容器主端口") }}</p>
            </div>
          </header>
          <div class="st-form-section-body">
            <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
              <div>
                <label class="st-label st-label--required">{{ t("实例名称") }}</label>
                <el-input
                  v-model="installModal.name"
                  :aria-label="t('实例名称')"
                  class="mono"
                  :class="{ 'st-field-invalid': Boolean(installErrors.name) }"
                  :aria-invalid="Boolean(installErrors.name)"
                  :placeholder="t('例如 demo-jp')"
                />
                <p v-if="installErrors.name" class="st-field-error" role="alert">{{ installErrors.name }}</p>
                <p v-else class="st-hint">{{ t("以字母或数字开头，仅允许字母、数字、-、_，2–40 个字符") }}</p>
              </div>
              <div>
                <label class="st-label st-label--required">{{ t("容器端口") }}</label>
                <el-input-number
                  v-model="installModal.port"
                  :aria-label="t('容器端口')"
                  :min="1"
                  :max="65535"
                  class="st-el-number mono"
                  :class="{ 'st-field-invalid': Boolean(installErrors.port) }"
                  :aria-invalid="Boolean(installErrors.port)"
                />
                <p v-if="installErrors.port" class="st-field-error" role="alert">{{ installErrors.port }}</p>
                <p v-else class="st-hint">{{ t("容器内监听端口，不映射宿主机端口") }}</p>
              </div>
            </div>
          </div>
        </section>

        <ConverterDockerFields
          :form="installDockerForm"
          :networks="dockerNetworks"
          :network-details="dockerNetworkDetails"
          :loading="loadingDockerNetworks"
          :default-network="dockerResolvedNetwork"
          :show-ports="false"
          :numbered="true"
          :errors="installErrors"
          @refresh="loadDockerNetworks"
        />
        <p v-if="dockerNetworksError" class="st-hint !mt-0 text-warn">
          {{ t("读取网络列表失败（{error}），仍会自动识别当前网络；容器 IP 可以留空，由 Docker 自动分配。", { error: dockerNetworksError }) }}
        </p>

        <section class="st-form-section st-form-section--green">
          <header class="st-form-section-head">
            <span class="st-form-section-icon"><Settings2 class="h-3.5 w-3.5" /></span>
            <div class="st-form-section-copy">
              <h3 class="st-form-section-title">{{ t("6. 环境变量与自动更新") }}</h3>
              <p class="st-form-section-desc">{{ t("可选环境变量与镜像自动更新") }}</p>
            </div>
          </header>
          <div class="st-form-section-body">
            <div>
              <label class="st-label">{{ t("环境变量") }}</label>
              <UiTextarea
                v-model="installModal.envText"
                :placeholder="t('例如 LOG_LEVEL=info')"
                :aria-label="t('环境变量')"
                :class="{ 'st-field-invalid': Boolean(installErrors.envText) }"
                :aria-invalid="Boolean(installErrors.envText)"
              />
              <p v-if="installErrors.envText" class="st-field-error" role="alert">{{ installErrors.envText }}</p>
              <p v-else class="st-hint">{{ t("每行一项，格式为「名称=值」，最多 32 项；留空不设置。") }}</p>
            </div>
            <div class="st-install-auto-update">
              <label class="flex items-center gap-2.5 text-xs text-ink">
                <UiSwitch v-model="installModal.autoUpdate" :label="t('开启自动更新')" />
                {{ t("自动更新") }}
              </label>
              <label v-if="installModal.autoUpdate" class="flex items-center gap-2 text-xs text-ink-2">
                <span class="st-label st-label--required !mb-0">{{ t("检查间隔") }}</span>
                <el-input-number
                  v-model="installModal.updateIntervalSec"
                  :aria-label="t('自动更新检查间隔（秒）')"
                  :min="60"
                  :max="86400"
                  class="st-el-number !w-[100px] mono"
                  :class="{ 'st-field-invalid': Boolean(installErrors.updateIntervalSec) }"
                  :aria-invalid="Boolean(installErrors.updateIntervalSec)"
                />
                {{ t("秒") }}
              </label>
            </div>
            <p v-if="installErrors.updateIntervalSec" class="st-field-error" role="alert">
              {{ installErrors.updateIntervalSec }}
            </p>
            <p class="st-hint !mt-0">
              {{ t("安装完成后会自动检测版本并登记为托管后端。") }}
            </p>
          </div>
        </section>

      </form>
      <template #footer>
        <UiButton variant="quiet" size="sm" :disabled="installModal.submitting" @click="installModal.open = false">
          {{ t("取消") }}
        </UiButton>
        <UiButton type="submit" form="converter-install-form" variant="primary" size="sm" :loading="installModal.submitting">
          <Download v-if="!installModal.submitting" class="h-3.5 w-3.5" />
          {{ installModal.submitting ? t("提交安装任务...") : t("安装并启动") }}
        </UiButton>
      </template>
    </UiDialog>

    <!-- Container config dialog -->
    <UiDialog
      :open="configModal.open"
      :title="t('容器配置 · {name}', { name: configModal.name })"
      :description="t('运行中的实例保存后会自动重建并切换后端')"
      size="lg"
      @update:open="(value) => !value && (configModal.open = false)"
    >
      <form id="converter-config-form" class="space-y-4" @submit.prevent="submitConfig">
        <el-alert
          v-if="configModal.error"
          :title="configModal.error"
          type="error"
          :closable="false"
          show-icon
          class="st-el-alert"
        />
        <ConverterDockerFields
          :form="configDockerForm"
          :networks="dockerNetworks"
          :network-details="dockerNetworkDetails"
          :loading="loadingDockerNetworks"
          :default-network="dockerResolvedNetwork"
          :errors="configErrors"
          @refresh="loadDockerNetworks"
        />
        <p v-if="dockerNetworksError" class="st-hint !mt-0 text-warn">
          {{ t("读取网络列表失败（{error}），仍会自动识别当前网络。", { error: dockerNetworksError }) }}
        </p>
      </form>
      <template #footer>
        <UiButton variant="quiet" size="sm" :disabled="configModal.submitting" @click="configModal.open = false">
          {{ t("取消") }}
        </UiButton>
        <UiButton type="submit" form="converter-config-form" variant="primary" size="sm" :loading="configModal.submitting">
          <Save v-if="!configModal.submitting" class="h-3.5 w-3.5" />
          {{ configModal.submitting ? t("保存中...") : t("保存配置") }}
        </UiButton>
      </template>
    </UiDialog>

    <ConverterTaskCenter
      :open="taskCenter.open"
      :tasks="taskCenter.tasks"
      :active-count="taskCenter.activeCount"
      :selected-id="taskCenter.selectedId"
      :detail="taskCenter.detail"
      :detail-loading="taskCenter.detailLoading"
      @update:open="onTaskCenterOpenChange"
      @select="selectTask"
      @refresh="refreshTaskCenter(true)"
      @notify="(msg, tone) => emit('notify', msg, tone)"
    />

    <!-- Container logs dialog -->
    <UiDialog
      :open="logsDialog.open"
      :title="logsDialog.title"
      :description="t('最近 300 行容器输出（stdout / stderr）')"
      size="lg"
      @update:open="(value) => !value && (logsDialog.open = false)"
    >
      <div v-if="logsDialog.loading" class="flex items-center gap-2 text-xs text-ink-3">
        <el-icon class="is-loading"><RefreshCw class="h-3.5 w-3.5" /></el-icon>
        {{ t("正在加载日志...") }}
      </div>
      <pre v-else class="st-code-block whitespace-pre-wrap break-all text-[11px]">{{ logsDialog.text }}</pre>
      <template #footer>
        <UiButton
          :disabled="logsDialog.loading || !logsDialog.text"
          variant="quiet"
          size="sm"
          class="st-copy-compact"
          :class="{ 'is-copied': isCopied(LOGS_COPY_KEY) }"
          @click="copyLogs"
        >
          <Check v-if="isCopied(LOGS_COPY_KEY)" class="h-3.5 w-3.5" />
          <Copy v-else class="h-3.5 w-3.5" />
          {{ isCopied(LOGS_COPY_KEY) ? t("已复制") : t("复制日志") }}
        </UiButton>
        <UiButton :loading="logsDialog.loading" variant="quiet" size="sm" @click="refreshLogs">
          <RefreshCw v-if="!logsDialog.loading" class="h-3.5 w-3.5" />
          {{ t("刷新") }}
        </UiButton>
        <UiButton variant="quiet" size="sm" @click="logsDialog.open = false">{{ t("关闭") }}</UiButton>
      </template>
    </UiDialog>

    <ConfirmDialog
      :open="pendingDelete !== null"
      :title="t('卸载转换器实例')"
      :message="pendingDelete ? t('确认卸载「{name}」？将移除容器实例及对应托管后端。', { name: pendingDelete.name }) : ''"
      :confirm-label="t('卸载实例')"
      :loading="deleting"
      @update:open="(value) => !value && (pendingDelete = null)"
      @confirm="confirmDeleteInstance"
    />
  </div>
</template>
