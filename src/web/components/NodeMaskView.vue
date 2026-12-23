<script setup lang="ts">
import type { NodeMaskEvent, NodeMaskStatus, NodeMaskTask, RuntimeSettings } from "@shared/types";
import {
  Activity,
  AlertTriangle,
  ArrowRight,
  CheckCircle2,
  ChevronRight,
  CircleX,
  Clock3,
  Download,
  Globe,
  Layers,
  LockKeyhole,
  RefreshCw,
  Save,
  Server,
  ShieldCheck,
} from "lucide-vue-next";
import { computed, onBeforeUnmount, onMounted, reactive, ref, shallowRef } from "vue";
import { api } from "../api";
import { formatBytes, formatTime } from "../format";
import NodeMaskDetailPanel from "./NodeMaskDetailPanel.vue";
import UiButton from "./ui/UiButton.vue";
import UiSwitch from "./ui/UiSwitch.vue";

type FlowStage = {
  key: string;
  label: string;
  progress: number;
};

const FLOW_STAGE_DEFS: readonly FlowStage[] = [
  { key: "fetch", label: "拉取", progress: 20 },
  { key: "sanitize", label: "脱敏", progress: 45 },
  { key: "store", label: "假订阅", progress: 60 },
  { key: "dispatch", label: "后端转换", progress: 75 },
  { key: "restore", label: "还原", progress: 90 },
];

const emit = defineEmits<{ notify: [msg: string, tone?: "ok" | "err"] }>();

const status = ref<NodeMaskStatus | null>(null);
const settings = ref<RuntimeSettings | null>(null);
const loading = shallowRef(true);
const refreshing = shallowRef(false);
const saving = shallowRef(false);
const statusError = shallowRef("");
const settingsError = shallowRef("");
const saveError = shallowRef("");
const expandedId = shallowRef<number | null>(null);
const activeDetailId = shallowRef<number | null>(null);
const taskDetails = ref<Record<number, NodeMaskTask>>({});
const detailLoading = ref<Record<number, boolean>>({});
const detailError = ref<Record<number, string>>({});
const edit = reactive({ enabled: false, publicBaseUrl: "" });
let pollTimer: ReturnType<typeof setInterval> | null = null;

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
  if (!settings.value) return "设置加载中";
  if (draftDirty.value) return "修改待保存";
  return savedEnabled.value ? "已开启" : "已关闭";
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
  if (statusError.value) messages.push("运行状态：" + statusError.value);
  if (settingsError.value) messages.push("脱敏设置：" + settingsError.value);
  const title =
    statusError.value && settingsError.value
      ? "无法加载脱敏数据"
      : statusError.value
        ? "无法获取脱敏运行状态"
        : "无法读取节点脱敏设置";
  const hint =
    statusError.value && /404/.test(statusError.value)
      ? "后端服务可能仍在运行旧版本，请重新构建并重启 Subgate 后端后再试。"
      : "";
  return { title, message: messages.join(" ｜ "), hint };
});

const statTiles = computed(() => {
  const s = stats.value;
  const loaded = Boolean(s);
  return [
    {
      label: "活跃任务",
      icon: Activity,
      tone: "blue",
      value: loaded ? String(s?.activeTasks ?? 0) : "—",
      hint: loaded ? "正在脱敏或等待后端" : "等待状态数据",
      live: loaded && (s?.activeTasks ?? 0) > 0,
    },
    {
      label: "累计成功",
      icon: CheckCircle2,
      tone: "green",
      value: loaded ? String(s?.succeeded ?? 0) : "—",
      hint: loaded ? "累计任务 " + String(s?.totalTasks ?? 0) : "等待状态数据",
      live: false,
    },
    {
      label: "累计失败",
      icon: CircleX,
      tone: "rose",
      value: loaded ? String(s?.failed ?? 0) : "—",
      hint: loaded ? "失败即拒绝并清理" : "等待状态数据",
      live: false,
    },
    {
      label: "已脱敏节点",
      icon: Layers,
      tone: "violet",
      value: loaded ? String(s?.nodesMasked ?? 0) : "—",
      hint: loaded ? "成功还原的节点总数" : "等待状态数据",
      live: false,
    },
    {
      label: "暂存假订阅",
      icon: LockKeyhole,
      tone: "cyan",
      value: loaded ? String(s?.tokensActive ?? 0) : "—",
      hint: loaded ? formatBytes(s?.bytesActive ?? 0) + " 内存占用" : "等待状态数据",
      live: false,
    },
    {
      label: "后端回调",
      icon: Server,
      tone: "amber",
      value: loaded ? String(s?.callbackHits ?? 0) : "—",
      hint: loaded ? "累计创建 " + String(s?.tokensCreated ?? 0) + " 个凭证" : "等待状态数据",
      live: false,
    },
  ];
});

function errorMessage(err: unknown): string {
  return err instanceof Error ? err.message : "未知错误";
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
  if (task.status === "success") return "完成";
  if (task.status === "failed") return "失败";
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
  const current = FLOW_STAGE_DEFS.findIndex((item) => item.key === task.stage);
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
  return event.detail ? event.label + "：" + event.detail : event.label;
}

function eventTone(event: NodeMaskEvent): string {
  if (event.stage === "failed") return "is-danger";
  if (event.stage === "done" || event.stage === "success") return "is-ok";
  return "is-active";
}

function hasDetailsData(task: NodeMaskTask): boolean {
  const s = task.detailSummary;
  return Boolean(s && (s.uniqueValues > 0 || s.replacedTotal > 0 || s.usedValues > 0));
}

function hasActiveDetails(task: NodeMaskTask): boolean {
  return Boolean(task.details && task.details.length > 0) || hasDetailsData(task);
}

function shouldShowHistoryDetail(task: NodeMaskTask): boolean {
  if (task.status === "failed") {
    return hasDetailsData(task) || Boolean(detailLoading.value[task.id]);
  }
  return true;
}

function detailFor(task: NodeMaskTask): NodeMaskTask {
  return taskDetails.value[task.id] ?? task;
}

function toggleActiveDetail(id: number) {
  activeDetailId.value = activeDetailId.value === id ? null : id;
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

function toggleDetail(task: NodeMaskTask) {
  if (expandedId.value === task.id) {
    expandedId.value = null;
    return;
  }
  expandedId.value = task.id;
  if (task.status !== "failed" || hasDetailsData(task)) {
    void loadTaskDetail(task.id);
  }
}

function validateBaseUrl(raw: string): string {
  const value = raw.trim();
  if (!value) return "启用前请填写后端可访问的公开基础地址";
  if (value.length > 512) return "公开基础地址最多 512 个字符";
  try {
    const parsed = new URL(value);
    if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
      return "公开基础地址仅支持 http:// 或 https://";
    }
    if (parsed.username || parsed.password) return "公开基础地址不能包含账号或密码";
    if (parsed.search || parsed.hash) return "公开基础地址不能包含查询参数或片段";
    if (parsed.pathname && parsed.pathname !== "/") {
      return "公开基础地址只填写协议、域名和可选端口，不要带路径";
    }
  } catch {
    return "公开基础地址格式不正确";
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
    emit("notify", saved.nodeMaskEnabled ? "节点脱敏模式已开启并生效" : "节点脱敏模式已关闭", "ok");
    await refreshStatus(true);
  } catch (err) {
    saveError.value = errorMessage(err);
    emit("notify", "保存失败：" + saveError.value, "err");
  } finally {
    saving.value = false;
  }
}

onMounted(() => {
  void loadAll();
  pollTimer = setInterval(() => {
    if (!document.hidden) void refreshStatus(true);
  }, 1500);
});

onBeforeUnmount(() => {
  if (pollTimer) clearInterval(pollTimer);
});
</script>

<template>
  <div class="st-page nm-page">
    <section class="st-card nm-hero" aria-labelledby="node-mask-title">
      <div class="nm-hero-main">
        <header class="nm-hero-head">
          <span class="nm-hero-mark"><ShieldCheck class="h-5 w-5" /></span>
          <div class="nm-hero-copy">
            <div class="nm-hero-title-row">
              <h2 id="node-mask-title" class="nm-hero-title">节点脱敏模式</h2>
              <span
                class="st-pill st-pill--dot nm-state-pill"
                :class="savedEnabled ? 'st-pill--ok' : ''"
              >
                {{ savedEnabled ? "运行中" : "未开启" }}
              </span>
              <span v-if="draftDirty" class="st-pill st-pill--warn">有未保存的修改</span>
            </div>
            <p class="nm-hero-desc">
              网关代拉真实订阅，后端只接触请求级假订阅；响应返回后在本机还原真实节点，并立即销毁假订阅与回调地址。
            </p>
          </div>
          <div class="nm-switch-box">
            <div class="nm-switch-copy">
              <span class="nm-switch-title">模式开关</span>
              <span class="nm-switch-sub">{{ draftStateLabel }}</span>
            </div>
            <UiSwitch v-model="edit.enabled" :disabled="saving || !settings" label="启用节点脱敏模式" />
          </div>
        </header>

        <div class="nm-config">
          <div class="nm-config-field">
            <label class="st-label nm-config-label" for="node-mask-base-url">后端可访问的公开基础地址</label>
            <div class="nm-config-row">
              <el-input
                id="node-mask-base-url"
                v-model="edit.publicBaseUrl"
                aria-label="后端可访问的公开基础地址"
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
                  保存设置
                </UiButton>
              </div>
            </div>
            <p class="st-hint nm-config-hint">
              填写后端 subconverter 能访问到的 Subgate 公网地址（协议 + 域名 + 可选端口，不要带路径）。回调路径
              <code class="st-code">{{ callbackPath }}&lt;token&gt;</code>
              无需登录且 <code class="st-code">Cache-Control: no-store</code>；反向代理需放行该路径并关闭缓存与拦截。
            </p>
            <p v-if="publicBaseMissing" class="nm-field-error">开启节点脱敏前必须填写公开基础地址</p>
            <p v-else-if="saveError" class="nm-field-error">{{ saveError }}</p>
            <p v-else-if="settingsError" class="nm-field-error">设置加载失败：{{ settingsError }}</p>
          </div>

          <div class="nm-endpoint">
            <span class="nm-endpoint-label">回调地址预览</span>
            <code class="nm-endpoint-code">{{ callbackPreview }}</code>
            <span class="nm-endpoint-note">请求级令牌 · 内存暂存</span>
          </div>

          <ul class="nm-policy" aria-label="脱敏模式限制">
            <li class="nm-policy-item">仅 <code class="st-code">/sub</code> 与 <code class="st-code">/d/&lt;code&gt;</code> 走脱敏链路</li>
            <li class="nm-policy-item">
              不支持 <code class="st-code">upload</code> / <code class="st-code">filter_script</code> /
              <code class="st-code">sort_script</code>
            </li>
            <li class="nm-policy-item">任一步骤失败即拒绝并清理，不回退真实订阅</li>
          </ul>
        </div>
      </div>

      <aside class="nm-isolation" :class="{ 'is-idle': !savedEnabled }" aria-label="脱敏隔离链路">
        <div class="nm-isolation-head">
          <div class="nm-isolation-title">
            <span class="st-head-icon st-head-icon--blue"><Layers class="h-3.5 w-3.5" /></span>
            <div>
              <p class="nm-isolation-name">隔离链路</p>
              <p class="nm-isolation-sub">真实节点只在网关侧出现</p>
            </div>
          </div>
          <span class="st-pill" :class="savedEnabled ? 'st-pill--accent' : ''">
            {{ savedEnabled ? "隔离生效中" : "启用后生效" }}
          </span>
        </div>

        <div class="nm-zones">
          <div class="nm-zone nm-zone--gateway">
            <div class="nm-zone-cap"><ShieldCheck class="h-3.5 w-3.5" /> 网关侧</div>
            <div class="nm-zone-item"><Download class="h-3.5 w-3.5" /><span>拉取真实订阅</span></div>
            <div class="nm-zone-item"><RefreshCw class="h-3.5 w-3.5" /><span>还原真实节点</span></div>
          </div>
          <div class="nm-boundary" aria-hidden="true">
            <span class="nm-boundary-badge"><ArrowRight class="h-3.5 w-3.5" /></span>
            <span class="nm-boundary-label">假订阅 YAML</span>
          </div>
          <div class="nm-zone nm-zone--backend">
            <div class="nm-zone-cap"><Server class="h-3.5 w-3.5" /> 后端侧</div>
            <div class="nm-zone-item"><LockKeyhole class="h-3.5 w-3.5" /><span>只看到假值</span></div>
            <div class="nm-zone-item"><Clock3 class="h-3.5 w-3.5" /><span>请求结束即销毁</span></div>
          </div>
        </div>

        <div class="nm-isolation-foot">
          <span>仅存内存 · 默认 TTL 120 秒</span>
          <span>仅保留最近 200 条任务</span>
        </div>
      </aside>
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
        重新加载
      </UiButton>
    </section>

    <section class="nm-metrics" aria-label="节点脱敏运行指标">
      <article
        v-for="tile in statTiles"
        :key="tile.label"
        class="st-card st-metric-card nm-metric"
        :class="'nm-metric--' + tile.tone"
      >
        <div class="st-metric-head">
          <span class="st-metric-icon"><component :is="tile.icon" class="h-4 w-4" /></span>
          <span class="st-metric-label">{{ tile.label }}</span>
          <span v-if="tile.live" class="nm-metric-live" aria-hidden="true"></span>
        </div>
        <p class="st-metric-value nm-metric-value">{{ tile.value }}</p>
        <p class="st-metric-meta" :title="tile.hint">{{ tile.hint }}</p>
      </article>
    </section>

    <section class="st-card nm-section nm-live" aria-labelledby="node-mask-live-title">
      <header class="st-card-head nm-section-head">
        <div class="st-card-head-main">
          <span class="st-head-icon st-head-icon--teal"><Activity class="h-3.5 w-3.5" /></span>
          <div class="nm-section-copy">
            <div class="nm-section-title-row">
              <h2 id="node-mask-live-title" class="st-card-title">正在处理</h2>
              <span v-if="activeTasks.length > 0" class="nm-live-count">
                <span class="nm-live-dot"></span>{{ activeTasks.length }} 个任务
              </span>
              <span v-else class="st-pill">空闲</span>
            </div>
            <p class="st-card-meta">实时展示正在执行的脱敏阶段与等待后端转换的进度；假订阅生成后可展开查看脱敏明细，每 1.5 秒自动刷新。</p>
          </div>
        </div>
        <div class="st-card-head-actions">
          <UiButton variant="quiet" size="sm" :loading="refreshing" @click="refreshStatus()">
            <RefreshCw class="h-3.5 w-3.5" />
            刷新
          </UiButton>
        </div>
      </header>

      <div class="nm-section-body">
        <p v-if="loading && !status" class="nm-loading">
          <span class="st-spinner"></span>正在加载处理状态...
        </p>
        <div v-else-if="activeTasks.length > 0" class="nm-task-list">
          <article v-for="task in activeTasks" :key="task.id" class="nm-task-card">
            <div class="nm-task-head">
              <div class="nm-task-heading">
                <span class="st-pill st-pill--dot st-pill--accent">{{ statusLabel(task) }}</span>
                <span class="nm-task-title">目标 <strong class="mono">{{ task.target || "auto" }}</strong></span>
                <span class="nm-task-id mono">#{{ task.id }}</span>
                <span v-if="task.shortCode" class="st-pill">短链 {{ task.shortCode }}</span>
              </div>
              <span class="nm-task-elapsed mono">{{ elapsedOf(task) }}</span>
            </div>

            <div class="nm-progress-row">
              <div class="nm-progress" role="progressbar" :aria-valuenow="task.progress" aria-valuemin="0" aria-valuemax="100">
                <div class="nm-progress-bar" :style="{ width: task.progress + '%' }"></div>
              </div>
              <span class="nm-progress-pct mono">{{ task.progress }}%</span>
            </div>

            <div class="nm-stages" aria-label="脱敏阶段">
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
                <span v-if="task.sourceCount != null" class="nm-meta-item">来源 {{ task.sourceCount }}</span>
                <span v-if="task.nodeCount != null" class="nm-meta-item">节点 {{ task.nodeCount }}</span>
                <span v-if="task.backendName" class="nm-meta-item">后端 {{ task.backendName }}</span>
                <span
                  v-if="hasDetailsData(task) && task.detailSummary"
                  class="nm-meta-item"
                >脱敏 {{ task.detailSummary.uniqueValues }} 值</span>
                <span class="nm-meta-item">{{ formatTime(task.startedAt) }} 开始</span>
              </div>
              <p v-if="lastEventText(task)" class="nm-task-event">{{ lastEventText(task) }}</p>
            </div>

            <div v-if="hasActiveDetails(task)" class="nm-task-detail">
              <button
                type="button"
                class="nm-detail-toggle"
                :aria-expanded="activeDetailId === task.id"
                :aria-controls="'nm-active-detail-' + task.id"
                @click="toggleActiveDetail(task.id)"
              >
                <ShieldCheck class="h-3.5 w-3.5" />
                <span class="nm-detail-toggle-label">脱敏明细</span>
                <span class="nm-detail-toggle-count">
                  {{ task.details?.length ?? task.detailSummary?.storedValues ?? 0 }} 项
                </span>
                <ChevronRight
                  class="h-3.5 w-3.5 nm-chevron"
                  :class="{ 'is-open': activeDetailId === task.id }"
                />
              </button>
              <div
                :id="'nm-active-detail-' + task.id"
                class="nm-collapse"
                :class="{ 'is-open': activeDetailId === task.id }"
              >
                <div class="nm-collapse-inner">
                  <NodeMaskDetailPanel
                    :details="task.details ?? []"
                    :summary="task.detailSummary"
                    :status="task.status"
                  />
                </div>
              </div>
            </div>
          </article>
        </div>
        <div v-else class="nm-empty-panel">
          <span class="nm-empty-icon" :class="{ 'is-live': savedEnabled }">
            <Activity v-if="savedEnabled" class="h-4 w-4" />
            <LockKeyhole v-else class="h-4 w-4" />
          </span>
          <div class="nm-empty-copy">
            <p class="nm-empty-title">{{ savedEnabled ? "当前没有进行中的脱敏任务" : "节点脱敏模式尚未开启" }}</p>
            <p class="nm-empty-desc">
              {{ savedEnabled
                ? "访问 /sub 或短链 /d/<code> 且缓存未命中时，处理阶段会实时显示在这里。"
                : "在上方填写公开基础地址并开启模式后，脱敏请求会在这里显示实时进度。" }}
            </p>
          </div>
        </div>
      </div>
    </section>

    <section class="st-card nm-section nm-history" aria-labelledby="node-mask-history-title">
      <header class="st-card-head nm-section-head">
        <div class="st-card-head-main">
          <span class="st-head-icon st-head-icon--violet"><Clock3 class="h-3.5 w-3.5" /></span>
          <div class="nm-section-copy">
            <div class="nm-section-title-row">
              <h2 id="node-mask-history-title" class="st-card-title">最近记录</h2>
              <span class="st-pill">{{ historyTasks.length }} 条</span>
            </div>
            <p class="st-card-meta">
              仅保留内存中的最近 200 条脱敏处理任务，不写入数据库、不包含真实订阅地址或节点信息；点击记录查看脱敏明细、还原校验与阶段时间线。
            </p>
          </div>
        </div>
      </header>

      <div class="nm-section-body nm-history-body">
        <p v-if="loading && !status" class="nm-loading">
          <span class="st-spinner"></span>正在加载任务记录...
        </p>
        <div v-else-if="historyTasks.length === 0" class="nm-empty-panel">
          <span class="nm-empty-icon"><Clock3 class="h-4 w-4" /></span>
          <div class="nm-empty-copy">
            <p class="nm-empty-title">还没有已完成的脱敏任务</p>
            <p class="nm-empty-desc">
              {{ savedEnabled
                ? "访问 /sub 或短链 /d/<code> 产生转换请求后，完成记录会出现在这里。"
                : "先在上方启用节点脱敏并保存公开基础地址，生效后的处理记录会保留在这里。" }}
            </p>
          </div>
        </div>
        <div v-else class="nm-history-list">
          <article
            v-for="task in historyTasks"
            :key="task.id"
            class="nm-record"
            :class="{ 'is-open': expandedId === task.id }"
          >
            <button
              type="button"
              class="nm-record-head"
              :aria-expanded="expandedId === task.id"
              @click="toggleDetail(task)"
            >
              <span class="st-pill st-pill--dot nm-record-pill" :class="statusClass(task)">
                {{ statusLabel(task) }}
              </span>
              <span class="nm-record-main">
                <span class="nm-record-line">
                  <span class="nm-record-target">目标 <strong class="mono">{{ task.target || "auto" }}</strong></span>
                  <span class="nm-record-id mono">#{{ task.id }}</span>
                  <span v-if="task.shortCode" class="st-pill">短链 {{ task.shortCode }}</span>
                  <span
                    v-if="
                      task.status === 'success' &&
                      task.detailSummary &&
                      task.detailSummary.uniqueValues > 0
                    "
                    class="st-pill nm-verify-pill"
                    :class="task.detailSummary.verified ? 'st-pill--ok' : 'st-pill--warn'"
                  >
                    {{ task.detailSummary.verified ? "还原校验通过" : "未校验" }}
                  </span>
                </span>
                <span class="nm-record-meta">
                  <span class="nm-meta-item">{{ formatTime(task.startedAt) }}</span>
                  <span v-if="task.sourceCount != null" class="nm-meta-item">来源 {{ task.sourceCount }}</span>
                  <span v-if="task.nodeCount != null" class="nm-meta-item">节点 {{ task.nodeCount }}</span>
                  <span v-if="task.backendName" class="nm-meta-item">后端 {{ task.backendName }}</span>
                  <span
                    v-if="task.detailSummary && task.detailSummary.uniqueValues > 0"
                    class="nm-meta-item"
                  >脱敏 {{ task.detailSummary.uniqueValues }} 值</span>
                </span>
              </span>
              <span class="nm-record-side">
                <span class="nm-record-duration mono">{{ formatDuration(task.durationMs) }}</span>
                <span class="nm-record-toggle">
                  {{ expandedId === task.id ? "收起" : "阶段时间线" }}
                  <ChevronRight
                    class="h-3.5 w-3.5 nm-chevron"
                    :class="{ 'is-open': expandedId === task.id }"
                  />
                </span>
              </span>
            </button>

            <div v-if="expandedId === task.id" class="nm-record-body">
              <p v-if="task.error" class="nm-result-note is-error">
                <AlertTriangle class="h-3.5 w-3.5 shrink-0" />
                <span>{{ task.error }}</span>
              </p>
              <p v-else class="nm-result-note is-ok">
                <CheckCircle2 class="h-3.5 w-3.5 shrink-0" />
                <span>处理完成，假订阅与回调地址已清理</span>
              </p>
              <NodeMaskDetailPanel
                v-if="shouldShowHistoryDetail(task)"
                class="nm-record-detail"
                :details="detailFor(task).details ?? []"
                :summary="detailFor(task).detailSummary ?? task.detailSummary"
                :status="task.status"
                :loading="Boolean(detailLoading[task.id])"
                :error="detailError[task.id] ?? ''"
                @retry="loadTaskDetail(task.id, true)"
              />
              <div v-if="task.events.length" class="nm-record-timeline">
                <p class="nm-record-subtitle">处理阶段</p>
                <ol class="nm-timeline">
                  <li
                    v-for="(event, index) in task.events"
                    :key="task.id + '-' + index"
                    class="nm-timeline-item"
                    :class="{ 'is-final': index === task.events.length - 1 }"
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
          </article>
        </div>
      </div>
    </section>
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

/* 顶部隔离控制台 */
.nm-hero {
  display: grid;
  grid-template-columns: minmax(0, 1.22fr) minmax(380px, 0.92fr);
  overflow: hidden;
  border-color: color-mix(in srgb, var(--st-brand) 18%, var(--st-line));
  background:
    linear-gradient(
      135deg,
      color-mix(in srgb, var(--st-brand-soft) 42%, var(--st-bg)) 0%,
      var(--st-bg) 46%
    );
}
.nm-hero-main {
  min-width: 0;
  padding: 18px 20px;
}
.nm-hero-head {
  display: flex;
  align-items: flex-start;
  gap: 12px;
}
.nm-hero-mark {
  display: grid;
  flex: none;
  place-items: center;
  width: 40px;
  height: 40px;
  border-radius: 11px;
  background: var(--st-brand);
  color: var(--st-brand-ink);
  box-shadow: 0 8px 18px -10px color-mix(in srgb, var(--st-brand) 55%, transparent);
}
.nm-hero-copy {
  min-width: 0;
  flex: 1 1 auto;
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
  max-width: 64ch;
  margin: 5px 0 0;
  color: var(--st-ink-2);
  font-size: 12px;
  line-height: 1.6;
}
.nm-state-pill {
  vertical-align: middle;
}
.nm-switch-box {
  display: flex;
  flex: none;
  align-items: center;
  gap: 10px;
  margin-left: auto;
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
  gap: 10px;
  margin-top: 15px;
  padding-top: 14px;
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
.nm-endpoint {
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
.nm-endpoint-label {
  flex: none;
  color: var(--st-ink-3);
  font-size: 10.5px;
  font-weight: 550;
}
.nm-endpoint-code {
  min-width: 0;
  overflow-wrap: anywhere;
  color: var(--st-ink-2);
  font-family: var(--st-font-mono);
  font-size: 11px;
  line-height: 1.4;
}
.nm-endpoint-note {
  margin-left: auto;
  color: var(--st-ink-3);
  font-size: 10.5px;
  white-space: nowrap;
}
.nm-policy {
  display: flex;
  flex-wrap: wrap;
  gap: 5px 14px;
  margin: 0;
  padding: 0;
  list-style: none;
}
.nm-policy-item {
  position: relative;
  padding-left: 9px;
  color: var(--st-ink-3);
  font-size: 11px;
  line-height: 1.55;
}
.nm-policy-item::before {
  content: "";
  position: absolute;
  top: 0.62em;
  left: 0;
  width: 4px;
  height: 4px;
  border-radius: 50%;
  background: color-mix(in srgb, var(--st-brand) 68%, var(--st-ink-3));
}

/* 隔离链路面板 */
.nm-isolation {
  display: flex;
  flex-direction: column;
  gap: 12px;
  min-width: 0;
  padding: 16px 18px;
  border-left: 1px solid var(--st-line);
  background:
    radial-gradient(
      circle at 92% 0%,
      color-mix(in srgb, var(--st-brand-soft) 70%, transparent),
      transparent 56%
    ),
    var(--st-bg-soft);
}
.nm-isolation-head {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 8px;
}
.nm-isolation-title {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
}
.nm-isolation-name {
  margin: 0;
  color: var(--st-ink);
  font-family: var(--st-font-display);
  font-size: 12.5px;
  font-weight: 650;
  line-height: 1.35;
}
.nm-isolation-sub {
  margin: 1px 0 0;
  color: var(--st-ink-3);
  font-size: 10.5px;
  line-height: 1.4;
}
.nm-zones {
  display: grid;
  grid-template-columns: minmax(0, 1fr) auto minmax(0, 1fr);
  align-items: stretch;
  gap: 8px;
  flex: 1 1 auto;
}
.nm-zone {
  display: flex;
  flex-direction: column;
  justify-content: center;
  gap: 8px;
  min-width: 0;
  padding: 10px;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg);
  box-shadow: var(--st-shadow-1);
}
.nm-zone--gateway {
  border-color: color-mix(in srgb, var(--st-brand) 26%, var(--st-line));
}
.nm-zone--backend {
  border-style: dashed;
  border-color: color-mix(in srgb, var(--st-line-2) 82%, var(--st-line));
  background: color-mix(in srgb, var(--st-bg-soft) 46%, var(--st-bg));
}
.nm-zone-cap {
  display: flex;
  align-items: center;
  gap: 5px;
  color: var(--st-ink);
  font-size: 11px;
  font-weight: 650;
  line-height: 1.3;
}
.nm-zone--gateway .nm-zone-cap {
  color: var(--st-brand-text);
}
.nm-zone-item {
  display: flex;
  align-items: flex-start;
  gap: 6px;
  color: var(--st-ink-2);
  font-size: 11px;
  line-height: 1.45;
}
.nm-zone-item svg {
  flex: none;
  margin-top: 1px;
  color: var(--st-ink-3);
}
.nm-zone--gateway .nm-zone-item svg {
  color: var(--st-brand);
}
.nm-boundary {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 4px;
  width: 64px;
  padding: 0 2px;
  text-align: center;
}
.nm-boundary-badge {
  display: grid;
  place-items: center;
  width: 24px;
  height: 24px;
  border: 1px solid var(--st-brand-line);
  border-radius: 50%;
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
}
.nm-boundary-label {
  color: var(--st-ink-3);
  font-size: 9.5px;
  line-height: 1.3;
}
.nm-isolation-foot {
  display: flex;
  flex-wrap: wrap;
  justify-content: space-between;
  gap: 4px 10px;
  padding-top: 9px;
  border-top: 1px dashed var(--st-line);
  color: var(--st-ink-3);
  font-size: 10.5px;
  line-height: 1.45;
}
.nm-isolation.is-idle .nm-zone--backend {
  opacity: 0.72;
}
.nm-isolation.is-idle .nm-boundary-badge {
  border-color: var(--st-line);
  background: var(--st-bg);
  color: var(--st-ink-3);
}

/* 加载失败提示 */
.nm-alert {
  display: flex;
  align-items: flex-start;
  gap: 10px;
  padding: 10px 12px;
  border-color: color-mix(in srgb, var(--st-danger) 34%, var(--st-line));
  background: color-mix(in srgb, var(--st-danger-soft) 78%, var(--st-bg));
}
.nm-alert-icon {
  display: grid;
  flex: none;
  place-items: center;
  width: 26px;
  height: 26px;
  border-radius: 7px;
  background: var(--st-danger-soft);
  color: var(--st-danger);
}
.nm-alert-copy {
  min-width: 0;
  flex: 1 1 auto;
}
.nm-alert-title {
  margin: 0;
  color: var(--st-ink);
  font-size: 12px;
  font-weight: 650;
  line-height: 1.4;
}
.nm-alert-desc,
.nm-alert-hint {
  margin: 2px 0 0;
  color: var(--st-ink-2);
  font-size: 11.5px;
  line-height: 1.5;
}
.nm-alert-hint {
  color: var(--st-danger);
}

/* 指标 */
.nm-metrics {
  display: grid;
  grid-template-columns: repeat(6, minmax(0, 1fr));
  gap: 10px;
}
.nm-metric {
  min-width: 0;
  padding: 12px 14px;
}
.nm-metric--blue {
  --metric: var(--st-brand);
  --metric-soft: var(--st-brand-soft);
}
.nm-metric--green {
  --metric: var(--st-ok);
  --metric-soft: var(--st-ok-soft);
}
.nm-metric--rose {
  --metric: var(--st-danger);
  --metric-soft: var(--st-danger-soft);
}
.nm-metric--violet {
  --metric: var(--st-violet);
  --metric-soft: var(--st-violet-soft);
}
.nm-metric--cyan {
  --metric: var(--st-cyan);
  --metric-soft: var(--st-cyan-soft);
}
.nm-metric--amber {
  --metric: var(--st-warn);
  --metric-soft: var(--st-warn-soft);
}
.nm-metric-value {
  margin-top: 9px;
}
.nm-metric-live {
  flex: none;
  width: 6px;
  height: 6px;
  margin-left: auto;
  border-radius: 50%;
  background: var(--st-ok);
  box-shadow: 0 0 0 3px var(--st-ok-soft);
  animation: nm-pulse 1.8s ease-out infinite;
}

/* 通用区块 */
.nm-section {
  overflow: hidden;
}
.nm-section-head {
  align-items: center;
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
  padding: 14px 16px;
}
.nm-loading {
  display: flex;
  align-items: center;
  gap: 8px;
  margin: 0;
  padding: 14px 0;
  color: var(--st-ink-3);
  font-size: 12px;
}
.nm-live-count {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 20px;
  padding: 0 7px;
  border: 1px solid var(--st-brand-line);
  border-radius: 999px;
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
  font-size: 11px;
  font-weight: 550;
  line-height: 1;
  white-space: nowrap;
}
.nm-live-dot {
  width: 5px;
  height: 5px;
  border-radius: 50%;
  background: currentColor;
  animation: nm-pulse 1.8s ease-out infinite;
}

/* 空状态 */
.nm-empty-panel {
  display: flex;
  align-items: flex-start;
  gap: 10px;
  padding: 16px;
  border: 1px dashed var(--st-line);
  border-radius: 10px;
  background: color-mix(in srgb, var(--st-bg-soft) 52%, var(--st-bg));
}
.nm-empty-icon {
  display: grid;
  flex: none;
  place-items: center;
  width: 30px;
  height: 30px;
  border: 1px solid var(--st-line);
  border-radius: 9px;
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
  color: var(--st-ink-2);
  font-size: 12.5px;
  font-weight: 600;
  line-height: 1.4;
}
.nm-empty-desc {
  max-width: 68ch;
  margin: 2px 0 0;
  color: var(--st-ink-3);
  font-size: 11.5px;
  line-height: 1.55;
}

/* 实时任务 */
.nm-task-list {
  display: grid;
  gap: 10px;
}
.nm-task-card {
  padding: 12px 14px;
  border: 1px solid color-mix(in srgb, var(--st-brand) 24%, var(--st-line));
  border-radius: 10px;
  background:
    linear-gradient(
      180deg,
      color-mix(in srgb, var(--st-brand-soft) 28%, var(--st-bg)) 0%,
      var(--st-bg) 72%
    );
}
.nm-task-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
}
.nm-task-heading {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 5px 8px;
  min-width: 0;
}
.nm-task-title {
  color: var(--st-ink);
  font-size: 12.5px;
  line-height: 1.4;
}
.nm-task-id {
  color: var(--st-ink-3);
  font-size: 11px;
}
.nm-task-elapsed {
  flex: none;
  color: var(--st-ink-2);
  font-size: 12px;
  font-weight: 550;
  font-variant-numeric: tabular-nums;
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
  border-radius: 999px;
  background: linear-gradient(90deg, var(--st-brand), color-mix(in srgb, var(--st-cyan) 72%, var(--st-brand)));
  transition: width 0.28s ease-out;
}
.nm-progress-pct {
  flex: none;
  min-width: 34px;
  color: var(--st-brand-text);
  font-size: 11px;
  font-weight: 600;
  text-align: right;
  font-variant-numeric: tabular-nums;
}
.nm-stages {
  display: flex;
  align-items: flex-start;
  margin-top: 10px;
}
.nm-stage {
  position: relative;
  display: flex;
  flex: 1 1 0;
  flex-direction: column;
  align-items: center;
  gap: 4px;
  min-width: 0;
  color: var(--st-ink-3);
  font-size: 10.5px;
  line-height: 1.2;
}
.nm-stage:not(:first-child)::before {
  content: "";
  position: absolute;
  top: 4px;
  right: 50%;
  width: 100%;
  height: 1px;
  background: var(--st-line);
  z-index: 0;
}
.nm-stage-dot {
  position: relative;
  z-index: 1;
  width: 9px;
  height: 9px;
  border: 1.5px solid var(--st-line-2);
  border-radius: 50%;
  background: var(--st-bg);
  box-sizing: border-box;
}
.nm-stage-label {
  position: relative;
  z-index: 1;
  overflow: hidden;
  max-width: 100%;
  padding: 0 2px;
  background: color-mix(in srgb, var(--st-bg) 88%, transparent);
  text-overflow: ellipsis;
  white-space: nowrap;
}
.nm-stage.is-done {
  color: var(--st-ink-2);
}
.nm-stage.is-done .nm-stage-dot {
  border-color: var(--st-brand);
  background: var(--st-brand);
}
.nm-stage.is-done:not(:first-child)::before,
.nm-stage.is-active:not(:first-child)::before {
  background: color-mix(in srgb, var(--st-brand) 58%, var(--st-line));
}
.nm-stage.is-active {
  color: var(--st-brand-text);
  font-weight: 600;
}
.nm-stage.is-active .nm-stage-dot {
  border-color: var(--st-brand);
  background: var(--st-brand);
  box-shadow: 0 0 0 3px var(--st-brand-soft);
}
.nm-task-foot {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 5px 12px;
  margin-top: 10px;
  padding-top: 9px;
  border-top: 1px dashed var(--st-line);
}
.nm-meta-list {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 3px 0;
  min-width: 0;
  color: var(--st-ink-3);
  font-size: 11px;
  line-height: 1.45;
}
.nm-meta-item {
  padding: 0 8px;
  border-left: 1px solid var(--st-line);
  white-space: nowrap;
}
.nm-meta-item:first-child {
  padding-left: 0;
  border-left: 0;
}
.nm-task-event {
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
.nm-task-detail {
  margin-top: 10px;
}
.nm-detail-toggle {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  min-height: 30px;
  padding: 0 9px;
  border: 1px solid var(--st-line);
  border-radius: 7px;
  background: var(--st-bg);
  color: var(--st-ink-2);
  font: inherit;
  font-size: 11px;
  line-height: 1;
  cursor: pointer;
  transition:
    border-color var(--st-t-fast) var(--st-ease),
    background-color var(--st-t-fast) var(--st-ease),
    color var(--st-t-fast) var(--st-ease);
}
.nm-detail-toggle > svg:first-child {
  color: var(--st-brand);
}
.nm-detail-toggle-label {
  color: var(--st-ink);
  font-weight: 600;
}
.nm-detail-toggle-count {
  padding: 1px 5px;
  border-radius: 999px;
  background: var(--st-bg-sink);
  color: var(--st-ink-2);
  font-size: 10px;
  font-weight: 600;
  font-variant-numeric: tabular-nums;
}
.nm-detail-toggle .nm-chevron {
  color: var(--st-ink-3);
}
.nm-detail-toggle:focus-visible {
  outline: 2px solid var(--st-brand);
  outline-offset: 1px;
}
@media (hover: hover) and (pointer: fine) {
  .nm-detail-toggle:hover {
    border-color: color-mix(in srgb, var(--st-brand) 32%, var(--st-line));
    background: color-mix(in srgb, var(--st-brand-soft) 32%, var(--st-bg));
  }
}
.nm-detail-toggle[aria-expanded="true"] {
  border-color: color-mix(in srgb, var(--st-brand) 32%, var(--st-line));
  background: color-mix(in srgb, var(--st-brand-soft) 28%, var(--st-bg));
}
.nm-collapse {
  display: grid;
  grid-template-rows: 0fr;
  margin-top: 0;
  opacity: 0;
  visibility: hidden;
  transition:
    grid-template-rows 0.34s ease-out,
    opacity 0.34s ease-out,
    margin-top 0.34s ease-out,
    visibility 0s linear 0.34s;
}
.nm-collapse.is-open {
  grid-template-rows: 1fr;
  margin-top: 9px;
  opacity: 1;
  visibility: visible;
  transition:
    grid-template-rows 0.34s ease-out,
    opacity 0.34s ease-out,
    margin-top 0.34s ease-out,
    visibility 0s;
}
.nm-collapse-inner {
  min-height: 0;
  overflow: hidden;
}

/* 最近记录 */
.nm-history-body {
  padding-top: 12px;
}
.nm-history-list {
  display: grid;
  gap: 8px;
  max-height: clamp(240px, 46vh, 520px);
  overflow-y: auto;
  padding-right: 2px;
  scrollbar-gutter: stable;
}
.nm-record {
  overflow: hidden;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg);
  transition: border-color var(--st-t-fast) var(--st-ease), background-color var(--st-t-fast) var(--st-ease);
}
.nm-record.is-open {
  border-color: color-mix(in srgb, var(--st-brand) 32%, var(--st-line));
  background: color-mix(in srgb, var(--st-brand-soft) 16%, var(--st-bg));
}
.nm-verify-pill {
  font-size: 10px;
  white-space: nowrap;
}
.nm-record-head {
  display: grid;
  grid-template-columns: auto minmax(0, 1fr) auto;
  align-items: center;
  gap: 10px;
  width: 100%;
  min-height: 48px;
  padding: 9px 12px;
  border: 0;
  background: transparent;
  color: inherit;
  font: inherit;
  text-align: left;
  cursor: pointer;
}
.nm-record-head:focus-visible {
  outline: 2px solid var(--st-brand);
  outline-offset: -2px;
}
@media (hover: hover) and (pointer: fine) {
  .nm-record-head:hover {
    background: color-mix(in srgb, var(--st-brand) 5%, var(--st-bg-soft));
  }
}
.nm-record-pill {
  align-self: start;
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
  font-size: 12.5px;
  font-weight: 550;
  line-height: 1.4;
}
.nm-record-id {
  color: var(--st-ink-3);
  font-size: 11px;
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
  flex: none;
  flex-direction: column;
  align-items: flex-end;
  gap: 3px;
  padding-left: 4px;
}
.nm-record-duration {
  color: var(--st-ink-2);
  font-size: 11.5px;
  font-weight: 550;
  font-variant-numeric: tabular-nums;
}
.nm-record-toggle {
  display: inline-flex;
  align-items: center;
  gap: 2px;
  color: var(--st-ink-3);
  font-size: 10.5px;
  white-space: nowrap;
}
.nm-chevron {
  transition: transform 0.18s var(--st-ease);
}
.nm-chevron.is-open {
  transform: rotate(90deg);
}
.nm-record-body {
  padding: 10px 12px 12px;
  border-top: 1px solid var(--st-line);
  background: color-mix(in srgb, var(--st-bg-soft) 54%, var(--st-bg));
}
.nm-record-detail {
  margin-bottom: 2px;
}
.nm-record-subtitle {
  margin: 10px 0 7px;
  color: var(--st-ink-3);
  font-size: 10.5px;
  font-weight: 600;
  letter-spacing: 0.02em;
  line-height: 1.4;
}
.nm-result-note {
  display: flex;
  align-items: flex-start;
  gap: 6px;
  margin: 0 0 8px;
  font-size: 11.5px;
  line-height: 1.5;
}
.nm-result-note.is-ok {
  color: var(--st-ok);
}
.nm-result-note.is-error {
  color: var(--st-danger);
}
.nm-timeline {
  position: relative;
  display: grid;
  gap: 7px;
  margin: 0;
  padding: 0;
  list-style: none;
}
.nm-timeline::before {
  content: "";
  position: absolute;
  top: 8px;
  bottom: 8px;
  left: 4px;
  width: 1px;
  background: var(--st-line);
}
.nm-timeline-item {
  position: relative;
  display: grid;
  grid-template-columns: 9px auto minmax(0, 1fr);
  align-items: baseline;
  gap: 8px;
  font-size: 11px;
  line-height: 1.5;
}
.nm-timeline-dot {
  position: relative;
  z-index: 1;
  width: 9px;
  height: 9px;
  margin-top: 4px;
  border: 2px solid var(--st-line-2);
  border-radius: 50%;
  background: var(--st-bg);
  box-sizing: border-box;
}
.nm-timeline-dot.is-ok {
  border-color: var(--st-ok);
  background: var(--st-ok);
}
.nm-timeline-dot.is-danger {
  border-color: var(--st-danger);
  background: var(--st-danger);
}
.nm-timeline-dot.is-active {
  border-color: var(--st-brand);
  background: var(--st-brand);
}
.nm-timeline-time {
  color: var(--st-ink-3);
  font-size: 10.5px;
  font-variant-numeric: tabular-nums;
  white-space: nowrap;
}
.nm-timeline-main {
  display: flex;
  flex-wrap: wrap;
  align-items: baseline;
  gap: 2px 6px;
  min-width: 0;
}
.nm-timeline-label {
  color: var(--st-ink);
  font-weight: 550;
}
.nm-timeline-detail {
  color: var(--st-ink-3);
  overflow-wrap: anywhere;
}

@keyframes nm-pulse {
  0%,
  100% {
    opacity: 1;
  }
  50% {
    opacity: 0.35;
  }
}

@media (max-width: 1279px) {
  .nm-metrics {
    grid-template-columns: repeat(3, minmax(0, 1fr));
  }
}
@media (max-width: 1180px) {
  .nm-hero {
    grid-template-columns: minmax(0, 1fr);
  }
  .nm-isolation {
    border-top: 1px solid var(--st-line);
    border-left: 0;
  }
  .nm-zones {
    grid-template-columns: minmax(0, 1fr) auto minmax(0, 1fr);
  }
}
@media (max-width: 767px) {
  .nm-hero-main {
    padding: 14px;
  }
  .nm-isolation {
    padding: 14px;
  }
  .nm-section-body {
    padding: 12px;
  }
  .nm-section-head {
    align-items: flex-start;
  }
  .nm-history-body {
    padding-top: 10px;
  }
}
@media (max-width: 639px) {
  .nm-page {
    gap: 10px;
  }
  .nm-hero-head {
    flex-wrap: wrap;
  }
  .nm-hero-mark {
    width: 34px;
    height: 34px;
    border-radius: 9px;
  }
  .nm-hero-title {
    font-size: 16px;
  }
  .nm-switch-box {
    order: 3;
    width: 100%;
    margin-left: 0;
    justify-content: space-between;
  }
  .nm-config-row {
    grid-template-columns: minmax(0, 1fr);
  }
  .nm-config-actions :deep(.st-btn) {
    width: 100%;
    min-height: 36px;
  }
  .nm-section-head :deep(.st-btn),
  .nm-alert :deep(.st-btn) {
    min-height: 34px;
  }
  .nm-endpoint-note {
    margin-left: 0;
  }
  .nm-metrics {
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 8px;
  }
  .nm-metric {
    padding: 11px 12px;
  }
  .nm-metric-value {
    font-size: 23px;
  }
  .nm-empty-panel {
    padding: 12px;
  }
  .nm-history-list {
    max-height: none;
    overflow: visible;
    padding-right: 0;
  }
  .nm-record-head {
    grid-template-columns: auto minmax(0, 1fr);
    gap: 8px;
    padding: 10px;
  }
  .nm-record-side {
    grid-column: 2;
    flex-direction: row;
    align-items: center;
    justify-content: flex-start;
    gap: 8px;
    padding-left: 0;
  }
  .nm-record-body {
    padding: 10px;
  }
  .nm-task-card {
    padding: 10px;
  }
  .nm-task-detail {
    margin-top: 9px;
  }
  .nm-detail-toggle {
    min-height: 34px;
  }
  .nm-task-head {
    align-items: flex-start;
    flex-wrap: wrap;
  }
  .nm-task-event {
    white-space: normal;
  }
  .nm-meta-list,
  .nm-record-meta {
    gap: 2px 10px;
  }
  .nm-meta-item {
    padding: 0;
    border-left: 0;
  }
  .nm-zones {
    grid-template-columns: minmax(0, 1fr);
  }
  .nm-boundary {
    flex-direction: row;
    justify-content: center;
    width: auto;
    padding: 2px 0;
  }
  .nm-boundary-badge {
    transform: rotate(90deg);
  }
  .nm-stage-label {
    font-size: 10px;
  }
  .nm-alert {
    flex-wrap: wrap;
  }
  .nm-alert-copy {
    flex-basis: calc(100% - 36px);
  }
}
@media (prefers-reduced-motion: reduce) {
  .nm-progress-bar,
  .nm-chevron,
  .nm-record,
  .nm-collapse,
  .nm-detail-toggle {
    transition: none;
  }
  .nm-metric-live,
  .nm-live-dot {
    animation: none;
  }
}
</style>
