<script setup lang="ts">
import type { NodeMaskTask, NodeMaskStatus, RuntimeSettings } from "@shared/types";
import {
  Activity,
  AlertTriangle,
  CheckCircle2,
  Clock3,
  LockKeyhole,
  RefreshCw,
  Save,
  ShieldCheck,
} from "lucide-vue-next";
import { computed, onBeforeUnmount, onMounted, reactive, ref } from "vue";
import { api } from "../api";
import { formatBytes, formatTime } from "../format";
import UiButton from "./ui/UiButton.vue";
import UiSwitch from "./ui/UiSwitch.vue";

const emit = defineEmits<{ notify: [msg: string, tone?: "ok" | "err"] }>();

const status = ref<NodeMaskStatus | null>(null);
const settings = ref<RuntimeSettings | null>(null);
const loading = ref(true);
const refreshing = ref(false);
const saving = ref(false);
const loadError = ref("");
const saveError = ref("");
const expandedId = ref<number | null>(null);
const edit = reactive({ enabled: false, publicBaseUrl: "" });
let pollTimer: ReturnType<typeof setInterval> | null = null;

const activeTasks = computed(() => status.value?.active ?? []);
const historyTasks = computed(() =>
  (status.value?.recent ?? []).filter((task) => task.status !== "running"),
);
const stats = computed(() => status.value?.stats);
const publicBaseMissing = computed(
  () => edit.enabled && edit.publicBaseUrl.trim().length === 0,
);

const statTiles = computed(() => {
  const s = stats.value;
  return [
    { label: "活跃任务", value: String(s?.activeTasks ?? 0), hint: "正在脱敏或等待后端" },
    { label: "累计成功", value: String(s?.succeeded ?? 0), hint: "累计任务 " + String(s?.totalTasks ?? 0) },
    { label: "累计失败", value: String(s?.failed ?? 0), hint: "已失败关闭并清理" },
    { label: "已脱敏节点", value: String(s?.nodesMasked ?? 0), hint: "成功还原的节点总数" },
    {
      label: "暂存假订阅",
      value: String(s?.tokensActive ?? 0),
      hint: formatBytes(s?.bytesActive ?? 0) + " 内存占用",
    },
    {
      label: "后端回调",
      value: String(s?.callbackHits ?? 0),
      hint: "累计创建 " + String(s?.tokensCreated ?? 0) + " 个凭证",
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
  if (task.status === "success") return "st-pill st-pill--ok";
  if (task.status === "failed") return "st-pill st-pill--danger";
  return "st-pill st-pill--warn";
}

function toggleDetail(task: NodeMaskTask) {
  expandedId.value = expandedId.value === task.id ? null : task.id;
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
    loadError.value = "";
  } catch (err) {
    if (!silent) loadError.value = errorMessage(err);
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
    saveError.value = "";
  } catch (err) {
    loadError.value = errorMessage(err);
  }
}

async function loadAll() {
  await Promise.all([refreshStatus(), loadSettings()]);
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
  <div class="grid grid-cols-1 gap-3 lg:gap-4">
    <section class="st-card st-settings-section">
      <header class="st-settings-section-head">
        <div class="st-settings-head-main">
          <span class="st-head-icon st-head-icon--blue"><ShieldCheck class="h-3.5 w-3.5" /></span>
          <div>
            <h3>节点脱敏模式</h3>
            <p class="st-settings-section-desc">
              网关代拉真实订阅，后端只接触请求级假订阅；返回后本地还原真实节点并立即销毁假订阅与回调地址。
            </p>
          </div>
        </div>
        <div class="flex shrink-0 items-center gap-2.5">
          <span class="text-xs text-ink-3">{{ edit.enabled ? "已开启" : "已关闭" }}</span>
          <UiSwitch v-model="edit.enabled" label="启用节点脱敏模式" />
        </div>
      </header>
      <div class="st-settings-section-body grid grid-cols-1 gap-3">
        <div class="st-settings-block rounded-card border border-line bg-soft p-3.5">
          <div class="grid grid-cols-1 gap-3 md:grid-cols-[minmax(0,1fr)_auto] md:items-end">
            <div>
              <label class="st-label" for="node-mask-base-url">后端可访问的公开基础地址</label>
              <el-input
                id="node-mask-base-url"
                v-model="edit.publicBaseUrl"
                aria-label="后端可访问的公开基础地址"
                class="mono"
                placeholder="https://sub.example.com"
                :class="{ 'st-field-invalid': Boolean(saveError) || publicBaseMissing }"
                :disabled="saving"
              />
              <p class="st-hint">
                填写后端 subconverter 能访问到的 Subgate 公网地址（协议 + 域名 + 可选端口，不要带路径）。
                回调路径 <code>{{ status?.callbackPathPrefix ?? "/__sg/f/" }}&lt;token&gt;</code>
                只返回假订阅，无需登录，且 <code>Cache-Control: no-store</code>；反向代理需放行该路径且不要缓存、拦截或开启验证码。
              </p>
              <p v-if="publicBaseMissing" class="st-field-error text-xs text-danger">
                开启节点脱敏前必须填写公开基础地址
              </p>
            </div>
            <div class="flex items-center gap-2">
              <UiButton variant="primary" size="md" :loading="saving" @click="saveMaskSettings">
                <Save class="h-3.5 w-3.5" />
                保存设置
              </UiButton>
            </div>
          </div>
          <p v-if="saveError" class="mt-2 text-xs text-danger">{{ saveError }}</p>
          <div class="mt-3 flex flex-wrap gap-2 text-xs text-ink-3">
            <span class="st-pill">仅 /sub 与 /d/&lt;code&gt; 走脱敏链路</span>
            <span class="st-pill">不支持 upload / filter_script / sort_script</span>
            <span class="st-pill">失败即拒绝，不回退真实订阅</span>
          </div>
        </div>
      </div>
    </section>

    <p v-if="loadError" class="text-sm font-medium text-danger">加载脱敏状态失败：{{ loadError }}</p>

    <div class="grid grid-cols-2 gap-3 sm:grid-cols-3 xl:grid-cols-6">
      <div
        v-for="tile in statTiles"
        :key="tile.label"
        class="st-card rounded-card p-3.5"
      >
        <div class="text-xs text-ink-3">{{ tile.label }}</div>
        <div class="mt-1 text-xl font-medium tabular-nums">{{ tile.value }}</div>
        <div class="mt-1 truncate text-xs text-ink-3" :title="tile.hint">{{ tile.hint }}</div>
      </div>
    </div>

    <section class="st-card st-settings-section">
      <header class="st-settings-section-head">
        <div class="st-settings-head-main">
          <span class="st-head-icon st-head-icon--teal"><Activity class="h-3.5 w-3.5" /></span>
          <div>
            <h3>正在处理</h3>
            <p class="st-settings-section-desc">
              实时展示当前正在执行的脱敏阶段、节点数量和等待后端转换的进度。
            </p>
          </div>
        </div>
        <div class="flex shrink-0 items-center gap-2">
          <span class="st-pill">{{ activeTasks.length }} 个活跃</span>
          <UiButton variant="quiet" size="sm" :loading="refreshing" @click="refreshStatus()">
            <RefreshCw class="h-3.5 w-3.5" />
            刷新
          </UiButton>
        </div>
      </header>
      <div class="st-settings-section-body">
        <p v-if="loading && !status" class="st-hint">正在加载处理状态...</p>
        <div v-else-if="activeTasks.length === 0" class="nm-empty">
          <LockKeyhole class="h-5 w-5" />
          <div>
            <div class="font-medium">当前没有进行中的脱敏转换</div>
            <div class="mt-1 text-xs text-ink-3">
              开启后访问 /sub 或短链 /d/&lt;code&gt; 且有缓存未命中时，会在这里显示每个阶段。
            </div>
          </div>
        </div>
        <div v-else class="grid grid-cols-1 gap-3">
          <article v-for="task in activeTasks" :key="task.id" class="nm-task">
            <div class="flex flex-wrap items-center justify-between gap-2">
              <div class="flex min-w-0 items-center gap-2">
                <span :class="statusClass(task)">{{ statusLabel(task) }}</span>
                <span class="truncate text-sm font-medium">
                  目标 {{ task.target || "auto" }} · #{{ task.id }}
                </span>
                <span v-if="task.shortCode" class="st-pill">短链 {{ task.shortCode }}</span>
              </div>
              <span class="text-xs text-ink-3 tabular-nums">{{ elapsedOf(task) }}</span>
            </div>
            <div class="nm-progress mt-3" role="progressbar" :aria-valuenow="task.progress" aria-valuemin="0" aria-valuemax="100">
              <div class="nm-progress-bar" :style="{ width: task.progress + '%' }"></div>
            </div>
            <div class="mt-2 flex flex-wrap items-center gap-x-4 gap-y-1 text-xs text-ink-3">
              <span>{{ task.stageLabel }} · {{ task.progress }}%</span>
              <span v-if="task.sourceCount != null">来源 {{ task.sourceCount }}</span>
              <span v-if="task.nodeCount != null">节点 {{ task.nodeCount }}</span>
              <span v-if="task.backendName">后端 {{ task.backendName }}</span>
              <span>{{ formatTime(task.startedAt) }}</span>
            </div>
            <p v-if="task.events.length" class="mt-2 text-xs text-ink-3">
              {{ task.events[task.events.length - 1]?.label }}<template v-if="task.events[task.events.length - 1]?.detail">：{{ task.events[task.events.length - 1]?.detail }}</template>
            </p>
          </article>
        </div>
      </div>
    </section>

    <section class="st-card st-settings-section">
      <header class="st-settings-section-head">
        <div class="st-settings-head-main">
          <span class="st-head-icon st-head-icon--violet"><Clock3 class="h-3.5 w-3.5" /></span>
          <div>
            <h3>最近记录</h3>
            <p class="st-settings-section-desc">
              仅保留内存中的最近 200 条脱敏处理任务，不写入数据库、不包含真实订阅地址或节点信息；点击记录查看阶段时间线。
            </p>
          </div>
        </div>
        <span class="st-pill">{{ historyTasks.length }} 条</span>
      </header>
      <div class="st-settings-section-body">
        <p v-if="historyTasks.length === 0" class="st-hint">暂无已完成的脱敏任务。</p>
        <div v-else class="nm-list">
          <article
            v-for="task in historyTasks"
            :key="task.id"
            class="nm-record"
            :class="{ 'is-open': expandedId === task.id }"
          >
            <button type="button" class="nm-record-head" :aria-expanded="expandedId === task.id" @click="toggleDetail(task)">
              <span :class="statusClass(task)" class="shrink-0">{{ statusLabel(task) }}</span>
              <span class="min-w-0 flex-1 text-left">
                <span class="block truncate text-sm font-medium">
                  {{ task.target || "auto" }} · #{{ task.id }}
                  <template v-if="task.shortCode"> · 短链 {{ task.shortCode }}</template>
                </span>
                <span class="mt-0.5 block text-xs text-ink-3">
                  {{ formatTime(task.startedAt) }}
                  <template v-if="task.sourceCount != null"> · 来源 {{ task.sourceCount }}</template>
                  <template v-if="task.nodeCount != null"> · 节点 {{ task.nodeCount }}</template>
                  <template v-if="task.backendName"> · {{ task.backendName }}</template>
                </span>
              </span>
              <span class="shrink-0 text-right text-xs text-ink-3 tabular-nums">
                {{ formatDuration(task.durationMs) }}
                <span class="mt-1 block">{{ expandedId === task.id ? "收起" : "详情" }}</span>
              </span>
            </button>
            <div v-if="expandedId === task.id" class="nm-record-body">
              <p v-if="task.error" class="mb-2 flex items-start gap-1.5 text-xs text-danger">
                <AlertTriangle class="mt-0.5 h-3.5 w-3.5 shrink-0" />
                <span>{{ task.error }}</span>
              </p>
              <p v-else class="mb-2 flex items-center gap-1.5 text-xs text-ok">
                <CheckCircle2 class="h-3.5 w-3.5" />
                处理完成，假订阅与回调地址已清理
              </p>
              <ol class="nm-events">
                <li v-for="(event, index) in task.events" :key="task.id + '-' + index">
                  <span class="nm-event-time">{{ formatTime(event.at) }}</span>
                  <span class="nm-event-label">{{ event.label }}</span>
                  <span v-if="event.detail" class="nm-event-detail">{{ event.detail }}</span>
                </li>
              </ol>
            </div>
          </article>
        </div>
      </div>
    </section>
  </div>
</template>

<style scoped>
.nm-empty {
  display: flex;
  align-items: flex-start;
  gap: 10px;
  padding: 16px;
  border: 1px dashed var(--st-line, var(--border));
  border-radius: 12px;
  color: var(--st-ink-3, var(--muted-foreground));
}
.nm-task {
  padding: 12px;
  border: 1px solid var(--st-line, var(--border));
  border-radius: 12px;
  background: var(--st-soft, var(--card));
}
.nm-progress {
  height: 6px;
  overflow: hidden;
  border-radius: 999px;
  background: var(--st-line, var(--border));
}
.nm-progress-bar {
  height: 100%;
  border-radius: 999px;
  background: var(--st-brand, var(--primary));
  transition: width 0.25s ease-out;
}
.nm-list {
  display: grid;
  gap: 8px;
}
.nm-record {
  overflow: hidden;
  border: 1px solid var(--st-line, var(--border));
  border-radius: 12px;
  background: var(--st-soft, var(--card));
}
.nm-record-head {
  display: flex;
  width: 100%;
  align-items: center;
  gap: 10px;
  padding: 10px 12px;
  color: inherit;
  cursor: pointer;
  background: transparent;
  border: 0;
  text-align: left;
}
.nm-record-body {
  padding: 0 12px 12px;
  border-top: 1px solid var(--st-line, var(--border));
}
.nm-events {
  display: grid;
  gap: 6px;
  padding-top: 8px;
  font-size: 12px;
}
.nm-events li {
  display: grid;
  grid-template-columns: auto minmax(0, 1fr);
  column-gap: 8px;
  align-items: baseline;
}
.nm-event-time {
  color: var(--st-ink-3, var(--muted-foreground));
  font-variant-numeric: tabular-nums;
}
.nm-event-label {
  font-weight: 500;
}
.nm-event-detail {
  grid-column: 2;
  color: var(--st-ink-3, var(--muted-foreground));
}
@media (max-width: 639px) {
  .nm-record-head {
    padding: 10px;
  }
  .nm-record-body {
    padding: 0 10px 10px;
  }
}
</style>
