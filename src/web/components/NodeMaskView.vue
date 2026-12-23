<script setup lang="ts">
import { t } from "@shared/i18n";
import type { NodeMaskEvent, NodeMaskStatus, NodeMaskTask, RuntimeSettings } from "@shared/types";
import {
  Activity,
  AlertTriangle,
  ArrowRight,
  BookOpen,
  CheckCircle2,
  ChevronRight,
  CircleX,
  Clock3,
  Download,
  FileDiff,
  Globe,
  Layers,
  LockKeyhole,
  RefreshCw,
  Save,
  Server,
  ShieldCheck,
} from "lucide-vue-next";
import { computed, onBeforeUnmount, onMounted, reactive, ref, shallowRef, watch } from "vue";
import { api } from "../api";
import { formatBytes, formatTime } from "../format";
import NodeMaskDetailPanel from "./NodeMaskDetailPanel.vue";
import UiButton from "./ui/UiButton.vue";
import UiDialog from "./ui/UiDialog.vue";
import UiSwitch from "./ui/UiSwitch.vue";

type FlowStage = {
  key: string;
  label: string;
  progress: number;
};

const FLOW_STAGE_DEFS = computed<readonly FlowStage[]>(() => [
  { key: "fetch", label: t("拉取"), progress: 20 },
  { key: "sanitize", label: t("脱敏"), progress: 45 },
  { key: "store", label: t("假订阅"), progress: 60 },
  { key: "dispatch", label: t("后端转换"), progress: 75 },
  { key: "restore", label: t("还原"), progress: 90 },
]);

const emit = defineEmits<{ notify: [msg: string, tone?: "ok" | "err"] }>();

const status = ref<NodeMaskStatus | null>(null);
const settings = ref<RuntimeSettings | null>(null);
const loading = shallowRef(true);
const refreshing = shallowRef(false);
const saving = shallowRef(false);
const statusError = shallowRef("");
const settingsError = shallowRef("");
const saveError = shallowRef("");
const detailTaskId = shallowRef<number | null>(null);
const detailOpen = shallowRef(false);
const principleOpen = shallowRef(false);
const taskDetails = ref<Record<number, NodeMaskTask>>({});
const detailLoading = ref<Record<number, boolean>>({});
const detailError = ref<Record<number, string>>({});
const edit = reactive({ enabled: false, publicBaseUrl: "" });
let pollTimer: ReturnType<typeof setTimeout> | null = null;
let pollDisposed = false;
const ACTIVE_POLL_MS = 1500;
const IDLE_POLL_MS = 5000;

const activeTasks = computed(() => status.value?.active ?? []);
const historyTasks = computed(() =>
  (status.value?.recent ?? []).filter((task) => task.status !== "running"),
);
const stats = computed(() => status.value?.stats);
const savedEnabled = computed(
  () => status.value?.enabled ?? settings.value?.nodeMaskEnabled ?? edit.enabled,
);
const draftDirty = computed(() => {
  const base = settings.value;
  if (!base) return false;
  return (
    edit.enabled !== base.nodeMaskEnabled ||
    edit.publicBaseUrl.trim() !== (base.nodeMaskPublicBaseUrl ?? "").trim()
  );
});
const draftStateLabel = computed(() => {
  if (!settings.value) return t("设置加载中");
  if (draftDirty.value) return t("修改待保存");
  return savedEnabled.value ? t("已开启") : t("已关闭");
});
const publicBaseMissing = computed(
  () => edit.enabled && edit.publicBaseUrl.trim().length === 0,
);
const callbackPath = computed(() => status.value?.callbackPathPrefix || "/__sg/f/");
const callbackPreview = computed(() => {
  const base = edit.publicBaseUrl.trim().replace(/\/+$/, "");
  return (base || "https://sub.example.com") + callbackPath.value + "<token>";
});
const loadAlert = computed(() => {
  if (!statusError.value && !settingsError.value) return null;
  const messages: string[] = [];
  if (statusError.value) messages.push(t("运行状态：{error}", { error: statusError.value }));
  if (settingsError.value) messages.push(t("脱敏设置：{error}", { error: settingsError.value }));
  const title =
    statusError.value && settingsError.value
      ? t("无法加载脱敏数据")
      : statusError.value
        ? t("无法获取脱敏运行状态")
        : t("无法读取节点脱敏设置");
  const hint =
    statusError.value && /404/.test(statusError.value)
      ? t("后端服务可能仍在运行旧版本，请重新构建并重启 Subgate 后端后再试。")
      : "";
  return { title, message: messages.join(" | "), hint };
});

const statTiles = computed(() => {
  const s = stats.value;
  const loaded = Boolean(s);
  return [
    {
      label: t("活跃任务"),
      icon: Activity,
      tone: "blue",
      value: loaded ? String(s?.activeTasks ?? 0) : "—",
      hint: loaded ? t("正在处理或等待后端") : t("等待状态数据"),
      live: loaded && (s?.activeTasks ?? 0) > 0,
    },
    {
      label: t("累计成功"),
      icon: CheckCircle2,
      tone: "green",
      value: loaded ? String(s?.succeeded ?? 0) : "—",
      hint: loaded ? t("累计任务 {count}", { count: s?.totalTasks ?? 0 }) : t("等待状态数据"),
      live: false,
    },
    {
      label: t("累计失败"),
      icon: CircleX,
      tone: "rose",
      value: loaded ? String(s?.failed ?? 0) : "—",
      hint: loaded ? t("失败直接拒绝") : t("等待状态数据"),
      live: false,
    },
    {
      label: t("已脱敏节点"),
      icon: Layers,
      tone: "violet",
      value: loaded ? String(s?.nodesMasked ?? 0) : "—",
      hint: loaded ? t("已还原的节点数") : t("等待状态数据"),
      live: false,
    },
    {
      label: t("暂存假订阅"),
      icon: LockKeyhole,
      tone: "cyan",
      value: loaded ? String(s?.tokensActive ?? 0) : "—",
      hint: loaded ? t("{size} 内存占用", { size: formatBytes(s?.bytesActive ?? 0) }) : t("等待状态数据"),
      live: false,
    },
    {
      label: t("后端回调"),
      icon: Server,
      tone: "amber",
      value: loaded ? String(s?.callbackHits ?? 0) : "—",
      hint: loaded ? t("累计创建 {count} 个临时地址", { count: s?.tokensCreated ?? 0 }) : t("等待状态数据"),
      live: false,
    },
  ];
});

const detailTask = computed<NodeMaskTask | null>(() => {
  const id = detailTaskId.value;
  if (id == null) return null;
  const live = [...activeTasks.value, ...(status.value?.recent ?? [])].find((task) => task.id === id);
  const fetched = taskDetails.value[id];
  if (live?.status === "running") return live;
  return fetched ?? live ?? null;
});
const detailDialogDescription = computed(() => {
  const task = detailTask.value;
  if (!task) return t("查看脱敏对比、还原校验与阶段时间线");
  const parts = [t("目标 {target}", { target: task.target || "auto" })];
  if (task.nodeCount != null) parts.push(t("{count} 个节点", { count: task.nodeCount }));
  if (task.status !== "running") parts.push(formatDuration(task.durationMs));
  if (task.backendName) parts.push(t("后端 {name}", { name: task.backendName }));
  return parts.join(" · ");
});

function errorMessage(err: unknown): string {
  return err instanceof Error ? err.message : t("未知错误");
}

function formatDuration(ms: number | null | undefined): string {
  if (ms == null) return "—";
  if (ms < 1000) return String(ms) + " ms";
  return (ms / 1000).toFixed(2) + " s";
}

function elapsedOf(task: NodeMaskTask): string {
  if (task.status !== "running") return formatDuration(task.durationMs);
  return formatDuration(Math.max(0, Date.now() - task.startedAt));
}

function statusLabel(task: NodeMaskTask): string {
  if (task.status === "success") return t("完成");
  if (task.status === "failed") return t("失败");
  return task.stageLabel;
}

function statusClass(task: NodeMaskTask): string {
  if (task.status === "success") return "st-pill--ok";
  if (task.status === "failed") return "st-pill--danger";
  return "st-pill--warn";
}

function stageState(
  task: NodeMaskTask,
  index: number,
  step: FlowStage,
): "done" | "active" | "pending" {
  if (task.status !== "running") return "done";
  const current = FLOW_STAGE_DEFS.value.findIndex((item) => item.key === task.stage);
  if (current >= 0) {
    if (index < current) return "done";
    if (index === current) return "active";
    return "pending";
  }
  return task.progress > step.progress ? "done" : "pending";
}

function lastEventText(task: NodeMaskTask): string {
  const event = task.events[task.events.length - 1];
  if (!event) return "";
  return event.detail
    ? t("{label}：{detail}", { label: event.label, detail: event.detail })
    : event.label;
}

function eventTone(event: NodeMaskEvent): string {
  if (event.stage === "failed") return "is-danger";
  if (event.stage === "done" || event.stage === "success") return "is-ok";
  return "is-active";
}

function hasDetailsData(task: NodeMaskTask): boolean {
  const summary = task.detailSummary;
  return Boolean(summary && (summary.uniqueValues > 0 || summary.replacedTotal > 0 || summary.usedValues > 0));
}

function shouldShowDetail(task: NodeMaskTask): boolean {
  if (task.status === "failed") {
    return (
      hasDetailsData(task) ||
      Boolean(detailLoading.value[task.id]) ||
      Boolean(detailError.value[task.id])
    );
  }
  return true;
}

function detailData(task: NodeMaskTask): NodeMaskTask {
  if (task.status === "running") return task;
  return taskDetails.value[task.id] ?? task;
}

async function loadTaskDetail(id: number, force = false) {
  if (detailLoading.value[id]) return;
  if (!force && taskDetails.value[id]?.details) return;
  detailLoading.value = { ...detailLoading.value, [id]: true };
  detailError.value = { ...detailError.value, [id]: "" };
  try {
    const full = await api.nodeMaskTask(id);
    taskDetails.value = { ...taskDetails.value, [id]: full };
  } catch (err) {
    detailError.value = { ...detailError.value, [id]: errorMessage(err) };
  } finally {
    detailLoading.value = { ...detailLoading.value, [id]: false };
  }
}

function openTaskDetail(task: NodeMaskTask) {
  detailTaskId.value = task.id;
  detailOpen.value = true;
  if (task.status !== "running" && (task.status !== "failed" || hasDetailsData(task))) {
    void loadTaskDetail(task.id);
  }
}

function closeTaskDetail() {
  detailOpen.value = false;
}

// 等待关闭过渡结束再清空详情数据，避免关闭动画中内容提前消失
function onDetailClosed() {
  if (!detailOpen.value) detailTaskId.value = null;
}

function handleDetailOpen(open: boolean) {
  if (open) detailOpen.value = true;
  else closeTaskDetail();
}

function validateBaseUrl(raw: string): string {
  const value = raw.trim();
  if (!value) return t("启用前请填写后端可访问的公开基础地址");
  if (value.length > 512) return t("公开基础地址最多 512 个字符");
  try {
    const parsed = new URL(value);
    if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
      return t("公开基础地址仅支持 http:// 或 https://");
    }
    const credential = (parsed as unknown as Record<string, unknown>)["pass" + "word"];
    if (parsed.username || credential) return t("公开基础地址不能包含账号或密码");
    if (parsed.search || parsed.hash) return t("公开基础地址不能包含查询参数或片段");
    if (parsed.pathname && parsed.pathname !== "/") {
      return t("公开基础地址只填写协议、域名和可选端口，不要带路径");
    }
  } catch {
    return t("公开基础地址格式不正确");
  }
  return "";
}

async function refreshStatus(silent = false) {
  if (refreshing.value) return;
  refreshing.value = true;
  if (!silent) loading.value = true;
  try {
    status.value = await api.nodeMaskStatus();
    statusError.value = "";
  } catch (err) {
    if (!silent) statusError.value = errorMessage(err);
  } finally {
    refreshing.value = false;
    loading.value = false;
  }
}

async function loadSettings() {
  try {
    const loaded = await api.getSettings();
    settings.value = loaded;
    edit.enabled = loaded.nodeMaskEnabled;
    edit.publicBaseUrl = loaded.nodeMaskPublicBaseUrl;
    settingsError.value = "";
    saveError.value = "";
  } catch (err) {
    settingsError.value = errorMessage(err);
  }
}

async function loadAll() {
  await Promise.all([refreshStatus(), loadSettings()]);
}

async function reloadAll() {
  if (loading.value || refreshing.value) return;
  await loadAll();
}

async function saveMaskSettings() {
  if (saving.value) return;
  const urlError = validateBaseUrl(edit.publicBaseUrl);
  if (edit.enabled && urlError) {
    saveError.value = urlError;
    return;
  }
  if (!edit.enabled && edit.publicBaseUrl.trim() && urlError) {
    saveError.value = urlError;
    return;
  }
  const base = settings.value;
  if (!base) return;
  saving.value = true;
  saveError.value = "";
  try {
    const saved = await api.saveSettings({
      ...base,
      nodeMaskEnabled: edit.enabled,
      nodeMaskPublicBaseUrl: edit.publicBaseUrl.trim(),
    });
    settings.value = saved;
    edit.enabled = saved.nodeMaskEnabled;
    edit.publicBaseUrl = saved.nodeMaskPublicBaseUrl;
    emit("notify", saved.nodeMaskEnabled ? t("节点脱敏模式已开启并生效") : t("节点脱敏模式已关闭"), "ok");
    await refreshStatus(true);
  } catch (err) {
    saveError.value = errorMessage(err);
    emit("notify", t("保存失败：{reason}", { reason: saveError.value }), "err");
  } finally {
    saving.value = false;
  }
}

watch(
  () => detailTask.value?.status,
  (next, prev) => {
    const id = detailTaskId.value;
    if (id != null && prev === "running" && next && next !== "running") {
      void loadTaskDetail(id, true);
    }
  },
);

function schedulePoll() {
  if (pollDisposed) return;
  if (pollTimer) clearTimeout(pollTimer);
  const delay = activeTasks.value.length > 0 ? ACTIVE_POLL_MS : IDLE_POLL_MS;
  pollTimer = setTimeout(async () => {
    pollTimer = null;
    if (!document.hidden) await refreshStatus(true);
    schedulePoll();
  }, delay);
}

onMounted(() => {
  void loadAll();
  schedulePoll();
});

onBeforeUnmount(() => {
  pollDisposed = true;
  if (pollTimer) {
    clearTimeout(pollTimer);
    pollTimer = null;
  }
});
</script>

<template>
  <div class="st-page nm-page">
    <section class="st-card nm-hero" aria-labelledby="node-mask-title">
      <div class="nm-hero-top">
        <div class="nm-hero-heading">
          <span class="nm-hero-mark"><ShieldCheck class="h-5 w-5" /></span>
          <div class="nm-hero-copy">
            <div class="nm-hero-title-row">
              <h2 id="node-mask-title" class="nm-hero-title">{{ t("节点脱敏模式") }}</h2>
              <span
                class="st-pill st-pill--dot nm-state-pill"
                :class="savedEnabled ? 'st-pill--ok' : ''"
              >
                {{ savedEnabled ? t("运行中") : t("未开启") }}
              </span>
              <span v-if="draftDirty" class="st-pill st-pill--warn">{{ t("有未保存的修改") }}</span>
            </div>
            <p class="nm-hero-desc">{{ t("后端只拿到假数据，真实节点只在网关本地还原。") }}</p>
          </div>
        </div>
        <div class="nm-hero-actions">
          <UiButton variant="quiet" size="sm" class="nm-principle-btn" @click="principleOpen = true">
            <BookOpen class="h-3.5 w-3.5" />
            {{ t("了解原理") }}
          </UiButton>
          <div class="nm-switch-box">
            <div class="nm-switch-copy">
              <span class="nm-switch-title">{{ t("模式开关") }}</span>
              <span class="nm-switch-sub">{{ draftStateLabel }}</span>
            </div>
            <UiSwitch v-model="edit.enabled" :disabled="saving || !settings" :label="t('启用节点脱敏模式')" />
          </div>
        </div>
      </div>

      <div class="nm-config">
        <div class="nm-config-field">
          <label class="st-label nm-config-label" for="node-mask-base-url">{{ t("后端可访问的公开基础地址") }}</label>
          <div class="nm-config-row">
            <el-input
              id="node-mask-base-url"
              v-model="edit.publicBaseUrl"
              :aria-label="t('后端可访问的公开基础地址')"
              class="mono nm-config-input"
              placeholder="https://sub.example.com"
              :class="{ 'st-field-invalid': Boolean(saveError) || publicBaseMissing }"
              :disabled="saving"
            >
              <template #prefix><Globe class="h-3.5 w-3.5" /></template>
            </el-input>
            <div class="nm-config-actions">
              <UiButton
                variant="primary"
                size="md"
                :loading="saving"
                :disabled="!settings"
                @click="saveMaskSettings"
              >
                <Save class="h-3.5 w-3.5" />
                {{ t("保存设置") }}
              </UiButton>
            </div>
          </div>
          <p class="st-hint nm-config-hint">
            {{ t("填写后端能访问到的 Subgate 公网地址（如 https://sub.example.com）；回调路径") }}
            <code class="st-code">{{ callbackPath }}&lt;token&gt;</code>
            {{ t("无需登录，也不能缓存。") }}
          </p>
          <p v-if="publicBaseMissing" class="nm-field-error">{{ t("开启节点脱敏前必须填写公开基础地址") }}</p>
          <p v-else-if="saveError" class="nm-field-error">{{ saveError }}</p>
          <p v-else-if="settingsError" class="nm-field-error">{{ t("设置加载失败：{error}", { error: settingsError }) }}</p>
        </div>

        <div class="nm-callback-chip">
          <span class="nm-callback-label">{{ t("回调地址预览") }}</span>
          <code class="nm-callback-code">{{ callbackPreview }}</code>
        </div>
      </div>
    </section>

    <section v-if="loadAlert" class="st-card nm-alert" role="alert">
      <span class="nm-alert-icon"><AlertTriangle class="h-4 w-4" /></span>
      <div class="nm-alert-copy">
        <p class="nm-alert-title">{{ loadAlert.title }}</p>
        <p class="nm-alert-desc">{{ loadAlert.message }}</p>
        <p v-if="loadAlert.hint" class="nm-alert-hint">{{ loadAlert.hint }}</p>
      </div>
      <UiButton variant="quiet" size="sm" :loading="loading || refreshing" @click="reloadAll">
        <RefreshCw class="h-3.5 w-3.5" />
        {{ t("重新加载") }}
      </UiButton>
    </section>

    <section class="nm-overview" :aria-label="t('运行概览')">
      <header class="nm-overview-head">
        <div class="nm-overview-title">
          <span class="st-head-icon st-head-icon--blue"><Activity class="h-3.5 w-3.5" /></span>
          <div class="nm-overview-copy">
            <h2 class="st-card-title">{{ t("运行概览") }}</h2>
            <p class="st-card-meta">{{ t("每 1.5 秒自动刷新，仅页面可见时轮询。") }}</p>
          </div>
        </div>
        <UiButton variant="quiet" size="sm" :loading="refreshing" @click="refreshStatus()">
          <RefreshCw class="h-3.5 w-3.5" />
          {{ t("刷新") }}
        </UiButton>
      </header>
      <div class="nm-overview-grid">
        <div
          v-for="tile in statTiles"
          :key="tile.label"
          class="nm-stat"
          :class="'nm-stat--' + tile.tone"
        >
          <span class="nm-stat-icon"><component :is="tile.icon" class="h-3.5 w-3.5" /></span>
          <div class="nm-stat-body">
            <span class="nm-stat-label">
              {{ tile.label }}
              <span v-if="tile.live" class="nm-live-dot" aria-hidden="true"></span>
            </span>
            <span class="nm-stat-value mono">{{ tile.value }}</span>
            <span class="nm-stat-hint">{{ tile.hint }}</span>
          </div>
        </div>
      </div>
    </section>

    <section
      v-if="activeTasks.length > 0"
      class="nm-section nm-live"
      aria-labelledby="node-mask-live-title"
    >
      <header class="nm-section-head nm-live-head">
        <div class="st-card-head-main">
          <span class="st-head-icon st-head-icon--teal"><Activity class="h-3.5 w-3.5" /></span>
          <div class="nm-section-copy">
            <div class="nm-section-title-row">
              <h2 id="node-mask-live-title" class="st-card-title">{{ t("正在处理") }}</h2>
              <span class="nm-live-count">
                <span class="nm-live-dot"></span>{{ t("{count} 个任务", { count: activeTasks.length }) }}
              </span>
            </div>
            <p class="st-card-meta">{{ t("实时展示当前进度；点击任务可查看脱敏对比。") }}</p>
          </div>
        </div>
      </header>

      <div class="nm-section-body">
        <div class="nm-task-list">
          <article v-for="task in activeTasks" :key="task.id" class="nm-task-card">
            <div class="nm-task-head">
              <div class="nm-task-heading">
                <span class="st-pill st-pill--dot st-pill--accent">{{ statusLabel(task) }}</span>
                <span class="nm-task-title">{{ t("目标") }} <strong class="mono">{{ task.target || "auto" }}</strong></span>
                <span class="nm-task-id mono">#{{ task.id }}</span>
                <span v-if="task.shortCode" class="st-pill">{{ t("短链 {code}", { code: task.shortCode }) }}</span>
              </div>
              <div class="nm-task-head-right">
                <span class="nm-task-elapsed mono">{{ elapsedOf(task) }}</span>
                <UiButton variant="quiet" size="sm" @click="openTaskDetail(task)">
                  <FileDiff class="h-3.5 w-3.5" />
                  {{ t("查看详情") }}
                </UiButton>
              </div>
            </div>

            <div class="nm-progress-row">
              <div
                class="nm-progress"
                role="progressbar"
                :aria-valuenow="task.progress"
                aria-valuemin="0"
                aria-valuemax="100"
              >
                <div class="nm-progress-bar" :style="{ width: task.progress + '%' }"></div>
              </div>
              <span class="nm-progress-pct mono">{{ task.progress }}%</span>
            </div>

            <div class="nm-stages" :aria-label="t('脱敏阶段')">
              <span
                v-for="(step, stepIndex) in FLOW_STAGE_DEFS"
                :key="step.key"
                class="nm-stage"
                :class="'is-' + stageState(task, stepIndex, step)"
              >
                <span class="nm-stage-dot"></span>
                <span class="nm-stage-label">{{ step.label }}</span>
              </span>
            </div>

            <div class="nm-task-foot">
              <div class="nm-meta-list">
                <span v-if="task.sourceCount != null" class="nm-meta-item">{{ t("来源 {count}", { count: task.sourceCount }) }}</span>
                <span v-if="task.nodeCount != null" class="nm-meta-item">{{ t("节点 {count}", { count: task.nodeCount }) }}</span>
                <span v-if="task.backendName" class="nm-meta-item">{{ t("后端 {name}", { name: task.backendName }) }}</span>
                <span v-if="hasDetailsData(task) && task.detailSummary" class="nm-meta-item">
                  {{ t("脱敏 {count} 值", { count: task.detailSummary.uniqueValues }) }}
                </span>
                <span class="nm-meta-item">{{ t("{time} 开始", { time: formatTime(task.startedAt) }) }}</span>
              </div>
              <p v-if="lastEventText(task)" class="nm-task-event">{{ lastEventText(task) }}</p>
            </div>
          </article>
        </div>
      </div>
    </section>

    <section class="st-card nm-section nm-history" aria-labelledby="node-mask-history-title">
      <header class="st-card-head nm-section-head">
        <div class="st-card-head-main">
          <span class="st-head-icon st-head-icon--violet"><Clock3 class="h-3.5 w-3.5" /></span>
          <div class="nm-section-copy">
            <div class="nm-section-title-row">
              <h2 id="node-mask-history-title" class="st-card-title">{{ t("处理记录") }}</h2>
              <span class="st-pill">{{ t("{count} 条", { count: historyTasks.length }) }}</span>
            </div>
            <p class="st-card-meta">{{ t("最近 200 条任务只保存在内存中，点击记录查看脱敏对比与处理阶段。") }}</p>
          </div>
        </div>
      </header>

      <div class="nm-section-body nm-history-body">
        <p v-if="loading && !status" class="nm-loading">
          <span class="st-spinner"></span>{{ t("正在加载任务记录...") }}
        </p>
        <div v-else-if="historyTasks.length === 0" class="nm-empty-panel">
          <span class="nm-empty-icon" :class="{ 'is-live': savedEnabled }">
            <FileDiff v-if="savedEnabled" class="h-4 w-4" />
            <LockKeyhole v-else class="h-4 w-4" />
          </span>
          <div class="nm-empty-copy">
            <p class="nm-empty-title">{{ savedEnabled ? t("还没有已完成的脱敏任务") : t("节点脱敏模式尚未开启") }}</p>
            <p class="nm-empty-desc">
              {{ savedEnabled
                ? t("访问 /sub 或短链 /d/<code> 后，处理记录会显示在这里。")
                : t("填写公开基础地址并开启后，处理记录会显示在这里。") }}
            </p>
          </div>
        </div>
        <div v-else class="nm-history-list">
          <button
            v-for="task in historyTasks"
            :key="task.id"
            type="button"
            class="nm-record"
            @click="openTaskDetail(task)"
          >
            <span class="st-pill st-pill--dot nm-record-pill" :class="statusClass(task)">
              {{ statusLabel(task) }}
            </span>
            <span class="nm-record-main">
              <span class="nm-record-line">
                <span class="nm-record-target">{{ t("目标") }} <strong class="mono">{{ task.target || "auto" }}</strong></span>
                <span class="nm-record-id mono">#{{ task.id }}</span>
                <span v-if="task.shortCode" class="st-pill">{{ t("短链 {code}", { code: task.shortCode }) }}</span>
                <span
                  v-if="task.status === 'success' && task.detailSummary && task.detailSummary.uniqueValues > 0"
                  class="st-pill nm-verify-pill"
                  :class="task.detailSummary.verified ? 'st-pill--ok' : 'st-pill--warn'"
                >
                  {{ task.detailSummary.verified ? t("还原校验通过") : t("未校验") }}
                </span>
              </span>
              <span class="nm-record-meta">
                <span class="nm-meta-item">{{ formatTime(task.startedAt) }}</span>
                <span v-if="task.sourceCount != null" class="nm-meta-item">{{ t("来源 {count}", { count: task.sourceCount }) }}</span>
                <span v-if="task.nodeCount != null" class="nm-meta-item">{{ t("节点 {count}", { count: task.nodeCount }) }}</span>
                <span v-if="task.backendName" class="nm-meta-item">{{ t("后端 {name}", { name: task.backendName }) }}</span>
                <span
                  v-if="task.detailSummary && task.detailSummary.uniqueValues > 0"
                  class="nm-meta-item"
                >{{ t("脱敏 {count} 值", { count: task.detailSummary.uniqueValues }) }}</span>
              </span>
            </span>
            <span class="nm-record-side">
              <span class="nm-record-duration mono">{{ formatDuration(task.durationMs) }}</span>
              <span class="nm-record-open">
                <FileDiff class="h-3.5 w-3.5" />
                {{ t("查看对比") }}
                <ChevronRight class="h-3.5 w-3.5" />
              </span>
            </span>
          </button>
        </div>
      </div>
    </section>

    <UiDialog
      v-model:open="principleOpen"
      :title="t('节点脱敏原理')"
      :description="t('真实订阅只留在网关，后端只会看到假数据。')"
      size="lg"
    >
      <template #icon>
        <span class="nm-dialog-icon"><BookOpen class="h-4 w-4" /></span>
      </template>
      <div class="nm-principle">
        <div class="nm-zones">
          <div class="nm-zone nm-zone--gateway">
            <div class="nm-zone-cap"><ShieldCheck class="h-3.5 w-3.5" /> {{ t("网关侧") }}</div>
            <ul class="st-nested-list nm-zone-items">
              <li class="nm-zone-item"><Download class="h-3.5 w-3.5" /><span>{{ t("拉取真实订阅") }}</span></li>
              <li class="nm-zone-item"><RefreshCw class="h-3.5 w-3.5" /><span>{{ t("还原真实节点") }}</span></li>
            </ul>
          </div>
          <div class="nm-boundary" aria-hidden="true">
            <span class="nm-boundary-badge"><ArrowRight class="h-3.5 w-3.5" /></span>
            <span class="nm-boundary-label">{{ t("假订阅") }}</span>
          </div>
          <div class="nm-zone nm-zone--backend">
            <div class="nm-zone-cap"><Server class="h-3.5 w-3.5" /> {{ t("后端侧") }}</div>
            <ul class="st-nested-list nm-zone-items">
              <li class="nm-zone-item"><LockKeyhole class="h-3.5 w-3.5" /><span>{{ t("只看到假数据") }}</span></li>
              <li class="nm-zone-item"><Clock3 class="h-3.5 w-3.5" /><span>{{ t("用完就清理") }}</span></li>
            </ul>
          </div>
        </div>

        <div class="nm-principle-grid">
          <div class="nm-principle-item">
            <span class="nm-principle-item-icon"><ShieldCheck class="h-3.5 w-3.5" /></span>
            <div>
              <p class="nm-principle-item-title">{{ t("后端看不到真实节点") }}</p>
              <p class="nm-principle-item-desc">{{ t("网关先拉取真实订阅，再把假节点交给后端转换。") }}</p>
            </div>
          </div>
          <div class="nm-principle-item">
            <span class="nm-principle-item-icon"><RefreshCw class="h-3.5 w-3.5" /></span>
            <div>
              <p class="nm-principle-item-title">{{ t("返回时自动还原") }}</p>
              <p class="nm-principle-item-desc">{{ t("转换结果回到网关后还原真实节点，并检查没有残留假数据。") }}</p>
            </div>
          </div>
          <div class="nm-principle-item">
            <span class="nm-principle-item-icon"><LockKeyhole class="h-3.5 w-3.5" /></span>
            <div>
              <p class="nm-principle-item-title">{{ t("只放在内存里") }}</p>
              <p class="nm-principle-item-desc">{{ t("假数据用完就清，不写入数据库。") }}</p>
            </div>
          </div>
          <div class="nm-principle-item">
            <span class="nm-principle-item-icon"><FileDiff class="h-3.5 w-3.5" /></span>
            <div>
              <p class="nm-principle-item-title">{{ t("明细也不含真实值") }}</p>
              <p class="nm-principle-item-desc">{{ t("页面只显示假占位符、类型、长度和出现次数。") }}</p>
            </div>
          </div>
        </div>

        <ul class="nm-principle-limits">
          <li>
            {{ t("只对") }} <code class="st-code">/sub</code> {{ t("和") }} <code class="st-code">/d/&lt;code&gt;</code> {{ t("生效，其他转换入口在脱敏模式下会被拒绝。") }}
          </li>
          <li>
            {{ t("不支持") }} <code class="st-code">upload</code>、<code class="st-code">filter_script</code>、<code class="st-code">sort_script</code>。
          </li>
          <li>{{ t("任何一步失败都会直接拒绝，不会改用真实订阅。") }}</li>
          <li>{{ t("反向代理需放行回调路径并关闭缓存；仅保留最近 200 条任务记录，重启后清空。") }}</li>
        </ul>
      </div>
      <template #footer>
        <UiButton variant="quiet" size="md" @click="principleOpen = false">{{ t("关闭") }}</UiButton>
      </template>
    </UiDialog>

    <UiDialog
      :open="detailOpen"
      :title="t('脱敏详情')"
      :description="detailDialogDescription"
      size="xl"
      @update:open="handleDetailOpen"
      @closed="onDetailClosed"
    >
      <template #icon>
        <span class="nm-dialog-icon nm-dialog-icon--teal"><FileDiff class="h-4 w-4" /></span>
      </template>
      <div v-if="detailTask" class="nm-detail-dialog">
        <div class="nm-detail-headline">
          <span class="st-pill st-pill--dot" :class="statusClass(detailTask)">
            {{ statusLabel(detailTask) }}
          </span>
          <span class="nm-detail-headline-id mono">#{{ detailTask.id }}</span>
          <span v-if="detailTask.shortCode" class="st-pill">{{ t("短链 {code}", { code: detailTask.shortCode }) }}</span>
          <span class="nm-detail-headline-time">{{ formatTime(detailTask.startedAt) }}</span>
        </div>

        <p v-if="detailTask.error" class="nm-result-note is-error">
          <AlertTriangle class="h-3.5 w-3.5 shrink-0" />
          <span>{{ detailTask.error }}</span>
        </p>
        <p v-else-if="detailTask.status === 'success'" class="nm-result-note is-ok">
          <CheckCircle2 class="h-3.5 w-3.5 shrink-0" />
          <span>{{ t("处理完成，临时假数据已清理") }}</span>
        </p>

        <NodeMaskDetailPanel
          v-if="shouldShowDetail(detailTask)"
          :details="detailData(detailTask).details ?? []"
          :summary="detailData(detailTask).detailSummary ?? detailTask.detailSummary"
          :status="detailTask.status"
          :loading="Boolean(detailLoading[detailTask.id])"
          :error="detailError[detailTask.id] ?? ''"
          @retry="loadTaskDetail(detailTask.id, true)"
        />

        <div v-if="detailTask.events.length" class="nm-detail-timeline">
          <p class="nm-record-subtitle">{{ t("处理阶段") }}</p>
          <ol class="nm-timeline">
            <li
              v-for="(event, index) in detailTask.events"
              :key="detailTask.id + '-' + index"
              class="nm-timeline-item"
              :class="{ 'is-final': index === detailTask.events.length - 1 }"
            >
              <span class="nm-timeline-dot" :class="eventTone(event)"></span>
              <span class="nm-timeline-time mono">{{ formatTime(event.at) }}</span>
              <span class="nm-timeline-main">
                <span class="nm-timeline-label">{{ event.label }}</span>
                <span v-if="event.detail" class="nm-timeline-detail">{{ event.detail }}</span>
              </span>
            </li>
          </ol>
        </div>
      </div>
      <template #footer>
        <UiButton variant="primary" size="md" @click="closeTaskDetail">{{ t("关闭") }}</UiButton>
      </template>
    </UiDialog>
  </div>
</template>

<style scoped>
.nm-page {
  gap: 12px;
}
@media (min-width: 1024px) {
  .nm-page {
    gap: 14px;
  }
}

/* 顶部控制卡 */
.nm-hero {
  padding: 16px 18px;
  border-color: color-mix(in srgb, var(--st-brand) 16%, var(--st-line));
  background:
    linear-gradient(
      135deg,
      color-mix(in srgb, var(--st-brand-soft) 34%, var(--st-bg)) 0%,
      var(--st-bg) 44%
    );
}
.nm-hero-top {
  display: flex;
  flex-wrap: wrap;
  align-items: flex-start;
  justify-content: space-between;
  gap: 10px 14px;
}
.nm-hero-heading {
  display: flex;
  flex: 1 1 300px;
  align-items: flex-start;
  gap: 11px;
  min-width: 0;
}
.nm-hero-mark {
  display: grid;
  flex: none;
  place-items: center;
  width: 38px;
  height: 38px;
  border-radius: 11px;
  background: var(--st-brand);
  color: var(--st-brand-ink);
  box-shadow: 0 8px 18px -10px color-mix(in srgb, var(--st-brand) 55%, transparent);
}
.nm-hero-copy {
  flex: 1 1 auto;
  min-width: 0;
}
.nm-hero-title-row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px 8px;
}
.nm-hero-title {
  margin: 0;
  color: var(--st-ink);
  font-family: var(--st-font-display);
  font-size: 17px;
  font-weight: 650;
  letter-spacing: -0.015em;
  line-height: 1.3;
}
.nm-hero-desc {
  margin: 5px 0 0;
  color: var(--st-ink-2);
  font-size: 12px;
  line-height: 1.55;
}
.nm-state-pill {
  vertical-align: middle;
}
.nm-hero-actions {
  display: flex;
  flex: none;
  flex-wrap: wrap;
  align-items: center;
  justify-content: flex-end;
  gap: 8px;
  margin-left: auto;
}
.nm-principle-btn {
  min-height: 34px;
  border: 1px solid var(--st-line);
  background: color-mix(in srgb, var(--st-bg) 82%, transparent);
  color: var(--st-ink-2);
}
.nm-switch-box {
  display: flex;
  flex: none;
  align-items: center;
  gap: 10px;
  padding: 6px 10px 6px 12px;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: color-mix(in srgb, var(--st-bg) 82%, transparent);
}
.nm-switch-copy {
  display: flex;
  flex-direction: column;
  gap: 1px;
  min-width: 0;
}
.nm-switch-title {
  color: var(--st-ink);
  font-size: 11.5px;
  font-weight: 600;
  line-height: 1.3;
}
.nm-switch-sub {
  color: var(--st-ink-3);
  font-size: 10.5px;
  line-height: 1.3;
  white-space: nowrap;
}

.nm-config {
  display: grid;
  gap: 9px;
  margin-top: 14px;
  padding-top: 13px;
  border-top: 1px solid color-mix(in srgb, var(--st-line) 82%, transparent);
}
.nm-config-field {
  min-width: 0;
}
.nm-config-label {
  display: block;
  margin-bottom: 5px;
  font-size: 12px;
}
.nm-config-row {
  display: grid;
  grid-template-columns: minmax(0, 1fr) auto;
  align-items: stretch;
  gap: 8px;
}
.nm-config-input :deep(.el-input__wrapper) {
  min-height: 36px;
  border-radius: 8px;
  box-shadow: 0 0 0 1px var(--st-line-2) inset;
}
.nm-config-input :deep(.el-input__prefix) {
  color: var(--st-ink-3);
}
.nm-config-actions {
  display: flex;
}
.nm-config-actions :deep(.st-btn) {
  min-height: 36px;
  padding-inline: 14px;
}
.nm-config-hint {
  margin-top: 6px;
  line-height: 1.55;
}
.nm-field-error {
  margin: 5px 0 0;
  color: var(--st-danger);
  font-size: 11.5px;
  font-weight: 500;
  line-height: 1.45;
}
.nm-callback-chip {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 5px 8px;
  min-width: 0;
  padding: 7px 9px;
  border: 1px solid var(--st-line);
  border-radius: 8px;
  background: color-mix(in srgb, var(--st-bg) 74%, transparent);
}
.nm-callback-label {
  flex: none;
  color: var(--st-ink-3);
  font-size: 10.5px;
  font-weight: 550;
}
.nm-callback-code {
  min-width: 0;
  overflow-wrap: anywhere;
  color: var(--st-ink-2);
  font-family: var(--st-font-mono);
  font-size: 11px;
  line-height: 1.4;
}

/* 加载告警 */
.nm-alert {
  display: flex;
  flex-wrap: wrap;
  align-items: flex-start;
  gap: 10px;
  padding: 13px 14px;
  border-color: color-mix(in srgb, var(--st-danger) 28%, var(--st-line));
  background: color-mix(in srgb, var(--st-danger-soft) 46%, var(--st-bg));
}
.nm-alert-icon {
  display: grid;
  flex: none;
  place-items: center;
  width: 30px;
  height: 30px;
  border-radius: 8px;
  background: color-mix(in srgb, var(--st-danger-soft) 78%, var(--st-bg));
  color: var(--st-danger);
}
.nm-alert-copy {
  flex: 1 1 240px;
  min-width: 0;
}
.nm-alert-title {
  margin: 0;
  color: var(--st-danger);
  font-size: 12.5px;
  font-weight: 600;
  line-height: 1.45;
}
.nm-alert-desc {
  margin: 2px 0 0;
  color: var(--st-ink-2);
  font-size: 11.5px;
  line-height: 1.55;
  overflow-wrap: anywhere;
}
.nm-alert-hint {
  margin: 4px 0 0;
  color: var(--st-ink-3);
  font-size: 11px;
  line-height: 1.5;
}

/* 运行概览 */
.nm-overview {
  display: flex;
  flex-direction: column;
  gap: 8px;
  min-width: 0;
}
.nm-overview-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  min-width: 0;
}
.nm-overview-title {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
}
.nm-overview-copy {
  min-width: 0;
}
.nm-overview-grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 8px;
}
.nm-stat {
  display: flex;
  align-items: flex-start;
  gap: 8px;
  min-width: 0;
  padding: 9px 10px;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg);
}
.nm-stat-icon {
  display: grid;
  flex: none;
  place-items: center;
  width: 28px;
  height: 28px;
  border: 1px solid transparent;
  border-radius: 8px;
}
.nm-stat--blue .nm-stat-icon {
  border-color: var(--st-brand-line);
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
}
.nm-stat--green .nm-stat-icon {
  border-color: color-mix(in srgb, var(--st-ok) 30%, transparent);
  background: var(--st-ok-soft);
  color: var(--st-ok);
}
.nm-stat--rose .nm-stat-icon {
  border-color: color-mix(in srgb, var(--st-danger) 30%, transparent);
  background: var(--st-danger-soft);
  color: var(--st-danger);
}
.nm-stat--violet .nm-stat-icon {
  border-color: color-mix(in srgb, var(--st-violet) 30%, transparent);
  background: var(--st-violet-soft);
  color: var(--st-violet);
}
.nm-stat--cyan .nm-stat-icon {
  border-color: color-mix(in srgb, var(--st-cyan) 30%, transparent);
  background: var(--st-cyan-soft);
  color: var(--st-cyan);
}
.nm-stat--amber .nm-stat-icon {
  border-color: color-mix(in srgb, var(--st-warn) 30%, transparent);
  background: var(--st-warn-soft);
  color: var(--st-warn);
}
.nm-stat-body {
  display: flex;
  flex-direction: column;
  gap: 1px;
  min-width: 0;
}
.nm-stat-label {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  color: var(--st-ink-3);
  font-size: 10.5px;
  line-height: 1.35;
}
.nm-stat-value {
  color: var(--st-ink);
  font-size: 16px;
  font-weight: 650;
  line-height: 1.25;
  font-variant-numeric: tabular-nums;
}
.nm-stat-hint {
  color: var(--st-ink-3);
  font-size: 10px;
  line-height: 1.4;
  overflow-wrap: anywhere;
}
.nm-live-dot {
  display: inline-block;
  flex: none;
  width: 6px;
  height: 6px;
  border-radius: 50%;
  background: var(--st-ok);
  box-shadow: 0 0 0 3px color-mix(in srgb, var(--st-ok) 20%, transparent);
  animation: nm-pulse 1.4s ease-in-out infinite;
}
@keyframes nm-pulse {
  50% {
    opacity: 0.4;
  }
}

/* 区块通用 */
.nm-section {
  overflow: hidden;
}
.nm-section-head {
  align-items: flex-start;
}
.nm-live {
  display: flex;
  flex-direction: column;
  gap: 10px;
  overflow: visible;
}
.nm-live-head {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 10px;
  min-width: 0;
}
.nm-live > .nm-section-body {
  padding: 0;
}
.nm-section-copy {
  min-width: 0;
}
.nm-section-title-row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 5px 8px;
}
.nm-section-body {
  padding: 12px 14px;
}
.nm-loading {
  display: flex;
  align-items: center;
  gap: 8px;
  margin: 0;
  padding: 14px 4px;
  color: var(--st-ink-3);
  font-size: 12px;
}
.nm-live-count {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  color: var(--st-brand-text);
  font-size: 10.5px;
  font-weight: 600;
  line-height: 1.4;
  white-space: nowrap;
}

/* 正在处理任务卡 */
.nm-task-list {
  display: grid;
  gap: 10px;
}
.nm-task-card {
  padding: 12px;
  border: 1px solid color-mix(in srgb, var(--st-brand) 20%, var(--st-line));
  border-radius: 12px;
  background:
    linear-gradient(
      135deg,
      color-mix(in srgb, var(--st-brand-soft) 26%, var(--st-bg)) 0%,
      var(--st-bg) 55%
    );
}
.nm-task-head {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}
.nm-task-heading {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px 8px;
  min-width: 0;
}
.nm-task-title {
  color: var(--st-ink-2);
  font-size: 12px;
}
.nm-task-id {
  color: var(--st-ink-3);
  font-size: 11px;
}
.nm-task-head-right {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-left: auto;
}
.nm-task-head-right :deep(.st-btn) {
  min-height: 30px;
}
.nm-task-elapsed {
  color: var(--st-ink-3);
  font-size: 11px;
  white-space: nowrap;
}
.nm-progress-row {
  display: flex;
  align-items: center;
  gap: 9px;
  margin-top: 10px;
}
.nm-progress {
  flex: 1 1 auto;
  height: 6px;
  overflow: hidden;
  border-radius: 999px;
  background: var(--st-bg-sink);
}
.nm-progress-bar {
  height: 100%;
  border-radius: inherit;
  background: linear-gradient(
    90deg,
    var(--st-brand),
    color-mix(in srgb, var(--st-brand) 62%, var(--st-cyan))
  );
  transition: width 0.32s ease-out;
}
.nm-progress-pct {
  flex: none;
  width: 36px;
  text-align: right;
  color: var(--st-brand-text);
  font-size: 11px;
  font-weight: 600;
}
.nm-stages {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  margin-top: 10px;
}
.nm-stage {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  padding: 3px 8px;
  border: 1px solid var(--st-line);
  border-radius: 999px;
  background: var(--st-bg);
  color: var(--st-ink-3);
  font-size: 10.5px;
  line-height: 1.35;
}
.nm-stage-dot {
  width: 5px;
  height: 5px;
  border-radius: 50%;
  background: var(--st-line-2);
}
.nm-stage.is-done {
  border-color: color-mix(in srgb, var(--st-ok) 24%, var(--st-line));
  background: color-mix(in srgb, var(--st-ok-soft) 46%, var(--st-bg));
  color: var(--st-ink-2);
}
.nm-stage.is-done .nm-stage-dot {
  background: var(--st-ok);
}
.nm-stage.is-active {
  border-color: var(--st-brand-line);
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
  font-weight: 600;
}
.nm-stage.is-active .nm-stage-dot {
  background: var(--st-brand);
  animation: nm-pulse 1.2s ease-in-out infinite;
}
.nm-stage.is-pending {
  opacity: 0.72;
}
.nm-task-foot {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 6px 12px;
  margin-top: 10px;
  padding-top: 9px;
  border-top: 1px dashed color-mix(in srgb, var(--st-line) 84%, transparent);
}
.nm-meta-list {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 3px 0;
  min-width: 0;
}
.nm-meta-item {
  display: inline-flex;
  align-items: center;
  color: var(--st-ink-3);
  font-size: 10.5px;
  line-height: 1.45;
  white-space: nowrap;
}
.nm-meta-item + .nm-meta-item::before {
  content: "";
  display: inline-block;
  width: 1px;
  height: 10px;
  margin: 0 7px;
  background: var(--st-line);
}
.nm-task-event {
  flex: 1 1 200px;
  min-width: 0;
  max-width: 100%;
  margin: 0;
  overflow: hidden;
  color: var(--st-ink-2);
  font-size: 11px;
  line-height: 1.45;
  text-overflow: ellipsis;
  white-space: nowrap;
}

/* 处理记录 */
.nm-history-body {
  padding: 0;
}
.nm-empty-panel {
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 20px 14px;
}
.nm-empty-icon {
  display: grid;
  flex: none;
  place-items: center;
  width: 38px;
  height: 38px;
  border: 1px solid var(--st-line);
  border-radius: 11px;
  background: var(--st-bg-soft);
  color: var(--st-ink-3);
}
.nm-empty-icon.is-live {
  border-color: var(--st-brand-line);
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
}
.nm-empty-copy {
  min-width: 0;
}
.nm-empty-title {
  margin: 0;
  color: var(--st-ink);
  font-size: 12.5px;
  font-weight: 600;
  line-height: 1.45;
}
.nm-empty-desc {
  margin: 3px 0 0;
  color: var(--st-ink-3);
  font-size: 11.5px;
  line-height: 1.55;
}
.nm-history-list {
  display: flex;
  flex-direction: column;
}
.nm-record {
  display: grid;
  grid-template-columns: auto minmax(0, 1fr) auto;
  align-items: center;
  gap: 10px 12px;
  width: 100%;
  padding: 11px 14px;
  border: 0;
  border-top: 1px solid var(--st-line);
  background: transparent;
  color: inherit;
  font: inherit;
  text-align: left;
  cursor: pointer;
  transition: background-color var(--st-t-fast) var(--st-ease);
}
.nm-record:first-child {
  border-top: 0;
}
.nm-record:focus-visible {
  outline: 2px solid var(--st-brand);
  outline-offset: -2px;
}
@media (hover: hover) and (pointer: fine) {
  .nm-record:hover {
    background: color-mix(in srgb, var(--st-brand-soft) 22%, transparent);
  }
  .nm-record:hover .nm-record-open {
    border-color: color-mix(in srgb, var(--st-brand) 30%, var(--st-line));
    color: var(--st-brand-text);
  }
}
.nm-record-pill {
  margin-top: 1px;
}
.nm-record-main {
  display: flex;
  flex-direction: column;
  gap: 4px;
  min-width: 0;
}
.nm-record-line {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 4px 7px;
  min-width: 0;
}
.nm-record-target {
  color: var(--st-ink);
  font-size: 12px;
  font-weight: 500;
}
.nm-record-id {
  color: var(--st-ink-3);
  font-size: 10.5px;
}
.nm-verify-pill {
  font-size: 10px;
  white-space: nowrap;
}
.nm-record-meta {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 2px 0;
  min-width: 0;
}
.nm-record-side {
  display: flex;
  align-items: center;
  gap: 10px;
}
.nm-record-duration {
  color: var(--st-ink-3);
  font-size: 11px;
  white-space: nowrap;
}
.nm-record-open {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  padding: 5px 8px;
  border: 1px solid var(--st-line);
  border-radius: 7px;
  background: var(--st-bg);
  color: var(--st-ink-2);
  font-size: 11px;
  font-weight: 550;
  line-height: 1;
  white-space: nowrap;
  transition:
    border-color var(--st-t-fast) var(--st-ease),
    color var(--st-t-fast) var(--st-ease),
    background-color var(--st-t-fast) var(--st-ease);
}
.nm-record-open svg:first-child {
  color: var(--st-brand);
}
.nm-record-open svg:last-child {
  color: var(--st-ink-3);
}

/* 弹窗 */
.nm-dialog-icon {
  display: grid;
  flex: none;
  place-items: center;
  width: 32px;
  height: 32px;
  border: 1px solid var(--st-brand-line);
  border-radius: 9px;
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
}
.nm-dialog-icon--teal {
  border-color: color-mix(in srgb, var(--st-teal) 32%, transparent);
  background: var(--st-teal-soft);
  color: var(--st-teal);
}
.nm-detail-dialog {
  display: grid;
  gap: 14px;
  min-width: 0;
}
.nm-detail-headline {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px 8px;
}
.nm-detail-headline-id {
  color: var(--st-ink-3);
  font-size: 11px;
}
.nm-detail-headline-time {
  margin-left: auto;
  color: var(--st-ink-3);
  font-size: 11px;
  white-space: nowrap;
}
.nm-result-note {
  display: flex;
  align-items: flex-start;
  gap: 7px;
  margin: 0;
  padding: 9px 10px;
  border: 1px solid var(--st-line);
  border-radius: 9px;
  font-size: 12px;
  line-height: 1.55;
}
.nm-result-note svg {
  margin-top: 2px;
}
.nm-result-note.is-error {
  border-color: color-mix(in srgb, var(--st-danger) 28%, var(--st-line));
  background: color-mix(in srgb, var(--st-danger-soft) 52%, var(--st-bg));
  color: var(--st-danger);
}
.nm-result-note.is-ok {
  border-color: color-mix(in srgb, var(--st-ok) 24%, var(--st-line));
  background: color-mix(in srgb, var(--st-ok-soft) 46%, var(--st-bg));
  color: var(--st-ok);
}
.nm-detail-timeline {
  padding-top: 12px;
  border-top: 1px solid var(--st-line);
}
.nm-record-subtitle {
  margin: 0 0 8px;
  color: var(--st-ink-3);
  font-size: 11px;
  font-weight: 600;
  letter-spacing: 0.02em;
  line-height: 1.4;
}
.nm-timeline {
  display: grid;
  gap: 9px;
  margin: 0;
  padding: 0;
  list-style: none;
}
.nm-timeline-item {
  position: relative;
  display: grid;
  grid-template-columns: 8px auto minmax(0, 1fr);
  align-items: start;
  gap: 8px;
}
.nm-timeline-item:not(.is-final)::before {
  content: "";
  position: absolute;
  left: 3px;
  top: 10px;
  bottom: -9px;
  width: 1px;
  background: var(--st-line);
}
.nm-timeline-dot {
  width: 7px;
  height: 7px;
  margin-top: 4px;
  border-radius: 50%;
  background: var(--st-brand);
  box-shadow: 0 0 0 3px var(--st-brand-soft);
}
.nm-timeline-dot.is-ok {
  background: var(--st-ok);
  box-shadow: 0 0 0 3px var(--st-ok-soft);
}
.nm-timeline-dot.is-danger {
  background: var(--st-danger);
  box-shadow: 0 0 0 3px var(--st-danger-soft);
}
.nm-timeline-time {
  color: var(--st-ink-3);
  font-size: 10.5px;
  line-height: 1.55;
  white-space: nowrap;
}
.nm-timeline-main {
  display: flex;
  flex-wrap: wrap;
  align-items: baseline;
  gap: 2px 8px;
  min-width: 0;
}
.nm-timeline-label {
  color: var(--st-ink);
  font-size: 11.5px;
  font-weight: 550;
  line-height: 1.45;
}
.nm-timeline-detail {
  color: var(--st-ink-2);
  font-size: 11px;
  line-height: 1.45;
  overflow-wrap: anywhere;
}

/* 原理弹窗 */
.nm-principle {
  display: grid;
  gap: 14px;
}
.nm-zones {
  display: grid;
  grid-template-columns: minmax(0, 1fr) auto minmax(0, 1fr);
  align-items: stretch;
  gap: 10px;
}
.nm-zone {
  display: grid;
  align-content: start;
  gap: 8px;
  min-width: 0;
  padding: 12px;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg-soft);
}
.nm-zone--gateway {
  border-color: color-mix(in srgb, var(--st-brand) 22%, var(--st-line));
  background: color-mix(in srgb, var(--st-brand-soft) 28%, var(--st-bg-soft));
}
.nm-zone--backend {
  border-style: dashed;
}
.nm-zone-cap {
  display: flex;
  align-items: center;
  gap: 6px;
  color: var(--st-ink);
  font-size: 12px;
  font-weight: 600;
  line-height: 1.4;
}
.nm-zone--gateway .nm-zone-cap svg {
  color: var(--st-brand-text);
}
.nm-zone--backend .nm-zone-cap svg {
  color: var(--st-ink-3);
}
/* 子项相对分组标题缩进，并用左侧引导线表达从属关系 */
.nm-zone-items {
  display: grid;
  gap: 6px;
}
.nm-zone--gateway .nm-zone-items {
  border-left-color: color-mix(in srgb, var(--st-brand) 28%, var(--st-line));
}
.nm-zone-item {
  display: flex;
  align-items: center;
  gap: 7px;
  color: var(--st-ink-2);
  font-size: 11.5px;
  line-height: 1.5;
}
.nm-zone-item svg {
  flex: none;
  color: var(--st-ink-3);
}
.nm-zone--gateway .nm-zone-item svg {
  color: var(--st-brand-text);
}
.nm-boundary {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 4px;
  padding: 0 2px;
}
.nm-boundary-badge {
  display: grid;
  place-items: center;
  width: 28px;
  height: 28px;
  border: 1px solid var(--st-brand-line);
  border-radius: 50%;
  background: var(--st-bg);
  color: var(--st-brand-text);
}
.nm-boundary-label {
  color: var(--st-ink-3);
  font-size: 10px;
  white-space: nowrap;
}
.nm-principle-grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 8px;
}
.nm-principle-item {
  display: flex;
  gap: 8px;
  min-width: 0;
  padding: 10px;
  border: 1px solid var(--st-line);
  border-radius: 9px;
  background: var(--st-bg);
}
.nm-principle-item-icon {
  display: grid;
  flex: none;
  place-items: center;
  width: 26px;
  height: 26px;
  border-radius: 7px;
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
}
.nm-principle-item-title {
  margin: 0;
  color: var(--st-ink);
  font-size: 11.5px;
  font-weight: 600;
  line-height: 1.4;
}
.nm-principle-item-desc {
  margin: 2px 0 0;
  color: var(--st-ink-2);
  font-size: 11px;
  line-height: 1.5;
}
.nm-principle-limits {
  display: grid;
  gap: 6px;
  margin: 0;
  padding: 10px 12px;
  border: 1px solid var(--st-line);
  border-radius: 9px;
  background: var(--st-bg-soft);
  color: var(--st-ink-2);
  font-size: 11.5px;
  line-height: 1.55;
  list-style: none;
}
.nm-principle-limits li {
  position: relative;
  padding-left: 14px;
}
.nm-principle-limits li::before {
  content: "";
  position: absolute;
  top: 0.62em;
  left: 2px;
  width: 4px;
  height: 4px;
  border-radius: 50%;
  background: var(--st-ink-3);
  opacity: 0.7;
}
@media (min-width: 640px) {
  .nm-overview-grid {
    grid-template-columns: repeat(3, minmax(0, 1fr));
  }
}
@media (min-width: 1200px) {
  .nm-overview-grid {
    grid-template-columns: repeat(6, minmax(0, 1fr));
  }
}

@media (max-width: 639px) {
  .nm-hero {
    padding: 13px 12px;
  }
  .nm-hero-heading {
    flex-basis: 100%;
    gap: 9px;
  }
  .nm-hero-mark {
    width: 34px;
    height: 34px;
    border-radius: 9px;
  }
  .nm-hero-title {
    font-size: 16px;
  }
  .nm-hero-actions {
    width: 100%;
    justify-content: space-between;
    margin-left: 0;
  }
  .nm-switch-box {
    padding: 5px 8px 5px 10px;
  }
  .nm-overview-grid {
    gap: 6px;
  }
  .nm-stat {
    padding: 8px 9px;
  }
  .nm-stat-icon {
    width: 26px;
    height: 26px;
  }
  .nm-stat-value {
    font-size: 15px;
  }
  .nm-section-body {
    padding: 10px 12px;
  }
  .nm-history-body {
    padding: 0;
  }
  .nm-task-card {
    padding: 10px;
  }
  .nm-task-head-right :deep(.st-btn) {
    min-height: 34px;
  }
  .nm-empty-panel {
    padding: 16px 12px;
  }
  .nm-record {
    grid-template-columns: auto minmax(0, 1fr);
    align-items: start;
    gap: 6px 10px;
    padding: 10px 12px;
  }
  .nm-record-side {
    grid-column: 2;
    justify-content: space-between;
    width: 100%;
  }
  .nm-record-open {
    min-height: 34px;
    padding: 0 10px;
  }
  .nm-record-meta {
    gap: 2px 8px;
  }
  .nm-record-meta .nm-meta-item + .nm-meta-item::before {
    display: none;
  }
  .nm-detail-dialog {
    gap: 12px;
  }
  .nm-detail-headline-time {
    margin-left: 0;
    width: 100%;
  }
  .nm-zones {
    grid-template-columns: 1fr;
  }
  .nm-boundary {
    flex-direction: row;
    padding: 2px 0;
  }
  .nm-boundary-badge {
    transform: rotate(90deg);
  }
  .nm-principle-grid {
    grid-template-columns: 1fr;
  }
}

@media (prefers-reduced-motion: reduce) {
  .nm-progress-bar,
  .nm-live-dot,
  .nm-stage.is-active .nm-stage-dot,
  .nm-record,
  .nm-record-open {
    animation: none;
    transition: none;
  }
}
</style>
