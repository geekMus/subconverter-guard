<script setup lang="ts">
import type {
  AuditLogRecord,
  BackendListResponse,
  BackupInfo,
  LogStorageStats,
  RuntimeSettings,
} from "@shared/types";
import {
  Archive,
  Bell,
  Braces,
  Database,
  Download,
  FileJson,
  RefreshCw,
  Save,
  Server,
  ShieldAlert,
  Tag,
  ShieldCheck,
  Upload,
  Zap,
} from "lucide-vue-next";
import { computed, onMounted, reactive, ref } from "vue";
import { api } from "../api";
import { formatBytes, formatFullTime, formatTime } from "../format";
import EmptyState from "./ui/EmptyState.vue";
import UiSwitch from "./ui/UiSwitch.vue";

const props = defineProps<{
  pool: BackendListResponse | null;
  version?: string;
}>();

const emit = defineEmits<{
  notify: [msg: string, tone?: "ok" | "err"];
  configImported: [];
}>();

const form = reactive<RuntimeSettings>({
  rateLimitEnabled: true,
  rateLimitMax: 60,
  rateLimitWindowSec: 60,
  autoBanEnabled: false,
  autoBanThreshold: 120,
  autoBanDurationMin: 60,
  logRetentionDays: 30,
  logMaxRows: 200000,
  subIdParams: ["id", "sub_id", "subid", "token", "sub", "key", "subscribe"],
  subIdRegex: "",
  subIdRateLimitEnabled: false,
  subIdRateLimitMax: 120,
  subIdRateLimitWindowSec: 60,
  backupEnabled: false,
  backupIntervalHours: 24,
  backupKeep: 7,
  versionProvider: "",
  versionPrefix: "",
  versionSuffix: "",
});

const subIdParamsText = ref("");
const saving = ref(false);
const currentPassword = ref("");
const newPassword = ref("");
const confirmPassword = ref("");
const changingPassword = ref(false);
const alertTesting = ref(false);
const creatingBackup = ref(false);
const backups = ref<BackupInfo[]>([]);
const includeSecrets = ref(false);
const exporting = ref(false);
const importing = ref(false);
const fileInput = ref<HTMLInputElement | null>(null);
const auditItems = ref<AuditLogRecord[]>([]);
const auditLoading = ref(false);
const logStorage = ref<LogStorageStats | null>(null);

const versionPreview = computed(() => {
  const version = (props.version || "unknown").trim();
  const provider = form.versionProvider.trim();
  const render = (template: string) =>
    template.replaceAll("{version}", version).replaceAll("{provider}", provider);
  const core = render("subconverter v{version} backend");
  if (form.versionPrefix.trim() !== "" || form.versionSuffix.trim() !== "") {
    return `${render(form.versionPrefix)}${core}${render(form.versionSuffix)}`;
  }
  if (provider) return `${core} provided by ${provider}`;
  return core;
});

function formatInterval(sec: number): string {
  if (sec >= 3600 && sec % 3600 === 0) return `${sec / 3600} 小时`;
  if (sec >= 60) return `${Math.round(sec / 60)} 分钟`;
  return `${sec} 秒`;
}

async function loadLogStorage() {
  try {
    logStorage.value = await api.logStorage();
  } catch {
    logStorage.value = null;
  }
}

async function load() {
  try {
    const s = await api.getSettings();
    Object.assign(form, s);
    subIdParamsText.value = s.subIdParams.join(", ");
    loadLogStorage();
  } catch (err) {
    emit("notify", `加载设置失败：${err instanceof Error ? err.message : "未知错误"}`, "err");
  }
}

async function save() {
  saving.value = true;
  try {
    const payload: RuntimeSettings = {
      ...form,
      subIdParams: subIdParamsText.value
        .split(",")
        .map((x) => x.trim())
        .filter(Boolean),
    };
    const saved = await api.saveSettings(payload);
    Object.assign(form, saved);
    subIdParamsText.value = saved.subIdParams.join(", ");
    emit("notify", "设置已保存并立即生效", "ok");
    loadLogStorage();
  } catch (err) {
    emit("notify", `保存失败：${err instanceof Error ? err.message : "未知错误"}`, "err");
  } finally {
    saving.value = false;
  }
}

async function changePassword() {
  if (changingPassword.value) return;
  if (!currentPassword.value) {
    emit("notify", "请输入当前密码", "err");
    return;
  }
  if (newPassword.value.length < 8) {
    emit("notify", "新密码至少需要 8 个字符", "err");
    return;
  }
  if (newPassword.value !== confirmPassword.value) {
    emit("notify", "两次输入的新密码不一致", "err");
    return;
  }
  if (newPassword.value === currentPassword.value) {
    emit("notify", "新密码不能与当前密码相同", "err");
    return;
  }
  changingPassword.value = true;
  try {
    await api.changePassword(currentPassword.value, newPassword.value);
    currentPassword.value = "";
    newPassword.value = "";
    confirmPassword.value = "";
    emit("notify", "管理密码已修改，其他登录会话已失效", "ok");
    await loadAudit();
  } catch (err) {
    emit("notify", `修改密码失败：${err instanceof Error ? err.message : "未知错误"}`, "err");
  } finally {
    changingPassword.value = false;
  }
}

async function loadBackups() {
  try {
    backups.value = await api.backups();
  } catch {
    backups.value = [];
  }
}

async function createBackup() {
  creatingBackup.value = true;
  try {
    const res = await api.createBackup();
    emit("notify", `数据库备份完成：${res.backup.file}`, "ok");
    await loadBackups();
  } catch (err) {
    emit("notify", `备份失败：${err instanceof Error ? err.message : "未知错误"}`, "err");
  } finally {
    creatingBackup.value = false;
  }
}

async function sendTestAlert() {
  alertTesting.value = true;
  try {
    const res = await api.testAlert();
    emit(
      "notify",
      res.ok ? `测试告警已发送（状态码 ${res.status ?? 200}）` : `测试告警失败：${res.error ?? "未知错误"}`,
      res.ok ? "ok" : "err",
    );
  } catch (err) {
    emit("notify", `测试告警失败：${err instanceof Error ? err.message : "未知错误"}`, "err");
  } finally {
    alertTesting.value = false;
  }
}

async function exportConfig() {
  exporting.value = true;
  try {
    const data = await api.exportConfig(includeSecrets.value);
    const blob = new Blob([JSON.stringify(data, null, 2)], { type: "application/json" });
    const url = URL.createObjectURL(blob);
    const link = document.createElement("a");
    link.href = url;
    link.download = "subconverter-guard-config.json";
    link.click();
    URL.revokeObjectURL(url);
    emit("notify", "配置已导出到文件", "ok");
  } catch (err) {
    emit("notify", `导出失败：${err instanceof Error ? err.message : "未知错误"}`, "err");
  } finally {
    exporting.value = false;
  }
}

function chooseImportFile() {
  fileInput.value?.click();
}

async function importFile(event: Event) {
  const input = event.target as HTMLInputElement;
  const file = input.files?.[0];
  if (!file) return;
  importing.value = true;
  try {
    const text = await file.text();
    const parsed = JSON.parse(text);
    const res = await api.importConfig(parsed);
    emit("notify", `配置导入成功（${res.importedBackends} 个后端节点）`, "ok");
    emit("configImported");
    await load();
    await loadAudit();
  } catch (err) {
    emit("notify", `导入失败：${err instanceof Error ? err.message : "未知错误"}`, "err");
  } finally {
    importing.value = false;
    input.value = "";
  }
}

async function loadAudit() {
  auditLoading.value = true;
  try {
    const res = await api.audit(1, 20);
    auditItems.value = res.items;
  } catch {
    auditItems.value = [];
  } finally {
    auditLoading.value = false;
  }
}

const AUDIT_ACTION_LABELS: Record<string, string> = {
  "backend.create": "添加后端",
  "backend.update": "编辑后端",
  "backend.delete": "删除后端",
  "backend.action": "后端操作",
  "routing.update": "更新分配与缓存设置",
  "settings.update": "保存设置",
  "password.change": "修改管理密码",
  "password.change.failure": "修改管理密码失败",
  "cache.purge": "清除缓存",
  "config.import": "导入配置",
  "backup.create": "创建备份",
  "alert.test": "测试告警",
  "login.success": "登录成功",
  "login.failure": "登录失败",
  "login.blocked": "登录次数受限",
};

function auditLabel(action: string): string {
  return AUDIT_ACTION_LABELS[action] ?? action;
}

function auditTone(action: string): string {
  if (action.includes("delete") || action.includes("failure") || action.includes("blocked")) {
    return "st-pill--danger";
  }
  if (action.includes("create") || action.includes("import") || action === "login.success") {
    return "st-pill--ok";
  }
  if (action.includes("update") || action.includes("purge")) return "st-pill--accent";
  return "";
}

onMounted(() => {
  load();
  loadBackups();
  loadAudit();
});
</script>

<template>
  <div class="st-page">
    <form class="st-settings-grid" @submit.prevent="save">
      <!-- Rate limit -->
      <section class="st-card p-5 sm:p-6">
        <div class="flex items-start justify-between gap-4">
          <div class="flex items-start gap-3">
            <div
              class="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl bg-brand-soft text-brand-text"
            >
              <Zap class="h-4 w-4" />
            </div>
            <div>
              <h3 class="font-display text-[0.95rem] font-semibold text-ink">频率限制</h3>
              <p class="mt-0.5 text-xs leading-relaxed text-ink-3">
                按客户端 IP 限制请求频率，超出返回 429
              </p>
            </div>
          </div>
          <div class="flex shrink-0 items-center gap-2.5">
            <span class="hidden text-[11px] text-ink-3 sm:inline">
              {{ form.rateLimitEnabled ? "已启用" : "已关闭" }}
            </span>
            <UiSwitch v-model="form.rateLimitEnabled" label="启用频率限制" />
          </div>
        </div>

        <div class="mt-5 grid grid-cols-1 gap-4 border-t border-line pt-5 sm:grid-cols-2">
          <div>
            <label class="st-label">统计时间段（秒）</label>
            <input
              v-model.number="form.rateLimitWindowSec"
              type="number"
              min="1"
              max="3600"
              :disabled="!form.rateLimitEnabled"
              class="field mono"
            />
            <p class="st-hint">范围 1–3600 秒</p>
          </div>
          <div>
            <label class="st-label">单 IP 最大请求数</label>
            <input
              v-model.number="form.rateLimitMax"
              type="number"
              min="1"
              max="100000"
              :disabled="!form.rateLimitEnabled"
              class="field mono"
            />
            <p class="st-hint">单个 IP 在时间段内最多请求次数</p>
          </div>
        </div>
      </section>

      <!-- Auto ban -->
      <section class="st-card p-5 sm:p-6">
        <div class="flex items-start justify-between gap-4">
          <div class="flex items-start gap-3">
            <div
              class="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl bg-danger-soft text-danger"
            >
              <ShieldAlert class="h-4 w-4" />
            </div>
            <div>
              <h3 class="font-display text-[0.95rem] font-semibold text-ink">频繁触发后自动封禁</h3>
              <p class="mt-0.5 text-xs leading-relaxed text-ink-3">
                达到次数后自动临时拉黑 IP
              </p>
            </div>
          </div>
          <div class="flex shrink-0 items-center gap-2.5">
            <span class="hidden text-[11px] text-ink-3 sm:inline">
              {{ form.autoBanEnabled ? "已启用" : "已关闭" }}
            </span>
            <UiSwitch
              v-model="form.autoBanEnabled"
              :disabled="!form.rateLimitEnabled"
              label="启用自动封禁"
            />
          </div>
        </div>

        <div class="mt-5 grid grid-cols-1 gap-4 border-t border-line pt-5 sm:grid-cols-2">
          <div>
            <label class="st-label">触发次数</label>
            <input
              v-model.number="form.autoBanThreshold"
              type="number"
              min="5"
              max="100000"
              :disabled="!form.rateLimitEnabled || !form.autoBanEnabled"
              class="field mono"
            />
            <p class="st-hint">触发频率限制达到该次数后封禁，范围 5–100000</p>
          </div>
          <div>
            <label class="st-label">封禁时长（分钟）</label>
            <input
              v-model.number="form.autoBanDurationMin"
              type="number"
              min="1"
              :disabled="!form.rateLimitEnabled || !form.autoBanEnabled"
              class="field mono"
            />
            <p class="st-hint">到期后自动解除封禁</p>
          </div>
        </div>
      </section>

      <!-- Sub ID rate limit -->
      <section class="st-card p-5 sm:p-6">
        <div class="flex items-start justify-between gap-4">
          <div class="flex items-start gap-3">
            <div
              class="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl bg-ok-soft text-ok"
            >
              <ShieldCheck class="h-4 w-4" />
            </div>
            <div>
              <h3 class="font-display text-[0.95rem] font-semibold text-ink">按订阅 ID 限制频率</h3>
              <p class="mt-0.5 text-xs leading-relaxed text-ink-3">
                按订阅 ID 单独限制请求频率
              </p>
            </div>
          </div>
          <div class="flex shrink-0 items-center gap-2.5">
            <span class="hidden text-[11px] text-ink-3 sm:inline">
              {{ form.subIdRateLimitEnabled ? "已启用" : "已关闭" }}
            </span>
            <UiSwitch v-model="form.subIdRateLimitEnabled" label="启用订阅 ID 频率限制" />
          </div>
        </div>

        <div class="mt-5 grid grid-cols-1 gap-4 border-t border-line pt-5 sm:grid-cols-2">
          <div>
            <label class="st-label">统计时间段（秒）</label>
            <input
              v-model.number="form.subIdRateLimitWindowSec"
              type="number"
              min="1"
              max="3600"
              :disabled="!form.subIdRateLimitEnabled"
              class="field mono"
            />
            <p class="st-hint">范围 1–3600 秒</p>
          </div>
          <div>
            <label class="st-label">单订阅 ID 最大请求数</label>
            <input
              v-model.number="form.subIdRateLimitMax"
              type="number"
              min="1"
              max="100000"
              :disabled="!form.subIdRateLimitEnabled"
              class="field mono"
            />
            <p class="st-hint">超出返回 429</p>
          </div>
        </div>
      </section>

      <!-- Subscription ID extraction -->
      <section class="st-card space-y-4 p-5 sm:p-6">
        <div class="flex items-start gap-3">
          <div
            class="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl border border-line bg-soft text-ink-2"
          >
            <Braces class="h-4 w-4" />
          </div>
          <div>
            <h3 class="font-display text-[0.95rem] font-semibold text-ink">订阅 ID 识别规则</h3>
            <p class="mt-0.5 text-xs leading-relaxed text-ink-3">
              从请求参数中识别订阅 ID
            </p>
          </div>
        </div>

        <div class="space-y-4 border-t border-line pt-5">
          <div>
            <label class="st-label">参数名（用英文逗号分隔）</label>
            <input
              v-model="subIdParamsText"
              type="text"
              placeholder="id, sub_id, token, sub, key"
              class="field mono"
            />
            <p class="st-hint">例如 id, token, sub</p>
          </div>
          <div>
            <label class="st-label">自定义正则（可选）</label>
            <input
              v-model="form.subIdRegex"
              type="text"
              placeholder="例如 /client/subscribe/([A-Za-z0-9]+)"
              class="field mono"
            />
            <p class="st-hint">取括号内匹配内容；留空按参数名识别</p>
          </div>
        </div>
      </section>

      <!-- Public /version branding -->
      <section class="st-card space-y-4 p-5 sm:p-6 lg:col-span-2">
        <div class="flex items-start gap-3">
          <div
            class="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl border border-line bg-soft text-ink-2"
          >
            <Tag class="h-4 w-4" />
          </div>
          <div class="min-w-0 flex-1">
            <h3 class="font-display text-[0.95rem] font-semibold text-ink">公开 /version 标识</h3>
            <p class="mt-0.5 text-xs leading-relaxed text-ink-3">
              设置公网 <code class="st-code">/version</code> 的提供者和前后缀
            </p>
          </div>
        </div>
        <div class="grid grid-cols-1 gap-4 border-t border-line pt-5 sm:grid-cols-3">
          <div>
            <label class="st-label">提供者名称</label>
            <input
              v-model="form.versionProvider"
              type="text"
              maxlength="64"
              placeholder="例如 mus；留空则不显示 provided by"
              class="field mono"
            />
          </div>
          <div>
            <label class="st-label">自定义前缀（可选）</label>
            <input
              v-model="form.versionPrefix"
              type="text"
              maxlength="200"
              placeholder="例如 {provider} | "
              class="field mono"
            />
          </div>
          <div>
            <label class="st-label">自定义后缀（可选）</label>
            <input
              v-model="form.versionSuffix"
              type="text"
              maxlength="200"
              placeholder="例如 | v{version}"
              class="field mono"
            />
          </div>
        </div>
        <div class="rounded-field border border-line bg-soft px-3.5 py-3">
          <p class="text-[10.5px] tracking-[0.06em] text-ink-3">当前 /version 返回</p>
          <code class="mono mt-1 block break-all text-[12px] text-ink">{{ versionPreview }}</code>
          <p class="st-hint mt-2">
            留空不显示 provided by；前后缀支持 {version} 和 {provider}。
          </p>
        </div>
      </section>

      <!-- Log retention + backups -->
      <section class="st-card p-5 sm:p-6 lg:col-span-2">
        <div class="flex items-start gap-3">
          <div
            class="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl border border-line bg-soft text-ink-2"
          >
            <Database class="h-4 w-4" />
          </div>
          <div class="min-w-0 flex-1">
            <h3 class="font-display text-[0.95rem] font-semibold text-ink">日志保留与数据备份</h3>
            <p class="mt-0.5 text-xs leading-relaxed text-ink-3">
              定时清理过期数据并自动备份数据库
            </p>
            <div class="mt-4 grid max-w-2xl grid-cols-1 gap-4 border-t border-line pt-4 sm:grid-cols-2">
              <div>
                <label class="st-label">日志最长保留天数</label>
                <input
                  v-model.number="form.logRetentionDays"
                  type="number"
                  min="1"
                  max="3650"
                  class="field mono"
                />
                <p class="st-hint">范围 1–3650 天，默认 30 天</p>
              </div>
              <div>
                <label class="st-label">日志最大保留条数</label>
                <input
                  v-model.number="form.logMaxRows"
                  type="number"
                  min="1000"
                  max="10000000"
                  class="field mono"
                />
                <p class="st-hint">范围 1,000–10,000,000 条，默认 200,000 条</p>
              </div>
            </div>
            <div
              v-if="logStorage"
              class="mt-4 flex flex-wrap items-center gap-x-4 gap-y-1.5 rounded-field border border-line bg-soft px-3 py-2 text-[11px] text-ink-3"
            >
              <span>当前日志 <strong class="mono text-ink">{{ logStorage.totalLogs.toLocaleString() }}</strong> 条</span>
              <span>最早 <span class="mono text-ink-2">{{ logStorage.oldestTs ? formatTime(logStorage.oldestTs) : "—" }}</span></span>
              <span>最新 <span class="mono text-ink-2">{{ logStorage.newestTs ? formatTime(logStorage.newestTs) : "—" }}</span></span>
              <span>占用空间 <span class="mono text-ink-2">{{ formatBytes(logStorage.databaseBytes) }}</span></span>
              <span>每 {{ formatInterval(logStorage.cleanupIntervalSec) }} 自动清理</span>
              <span v-if="logStorage.expiredLogs + logStorage.overLimitLogs > 0" class="font-medium text-warn">
                待清理 {{ (logStorage.expiredLogs + logStorage.overLimitLogs).toLocaleString() }} 条
              </span>
            </div>

            <div class="mt-5 border-t border-line pt-5">
              <div class="flex items-start justify-between gap-4">
                <div>
                  <div class="text-[0.85rem] font-medium text-ink">自动备份数据库</div>
                  <p class="st-hint mt-1">
                    保存在服务器备份目录
                  </p>
                </div>
                <UiSwitch v-model="form.backupEnabled" label="启用自动备份" />
              </div>
              <div class="mt-4 grid grid-cols-1 gap-4 sm:grid-cols-2">
                <div>
                  <label class="st-label">备份间隔（小时）</label>
                  <input
                    v-model.number="form.backupIntervalHours"
                    type="number"
                    min="1"
                    max="720"
                    :disabled="!form.backupEnabled"
                    class="field mono"
                  />
                </div>
                <div>
                  <label class="st-label">保留备份份数</label>
                  <input
                    v-model.number="form.backupKeep"
                    type="number"
                    min="1"
                    max="100"
                    :disabled="!form.backupEnabled"
                    class="field mono"
                  />
                </div>
              </div>
              <div class="mt-4 flex flex-wrap items-center justify-between gap-2">
                <div class="space-y-1 text-[11px] text-ink-3">
                  <template v-if="backups.length > 0">
                    <div v-for="b in backups.slice(0, 3)" :key="b.file" class="flex items-center gap-2">
                      <Archive class="h-3 w-3 shrink-0" />
                      <span class="mono text-ink-2">{{ b.file }}</span>
                      <span class="mono">{{ (b.sizeBytes / 1024).toFixed(1) }} KB</span>
                      <span class="hidden sm:inline">{{ formatTime(b.createdAt) }}</span>
                    </div>
                  </template>
                  <span v-else>暂无备份文件</span>
                </div>
                <button
                  type="button"
                  class="st-btn st-btn--quiet st-btn--sm shrink-0"
                  :disabled="creatingBackup"
                  @click="createBackup"
                >
                  <Archive class="h-3.5 w-3.5" />
                  {{ creatingBackup ? "备份中..." : "立即备份" }}
                </button>
              </div>
            </div>
          </div>
        </div>
      </section>

      <div class="st-card st-toolbar-card flex flex-wrap items-center justify-between gap-3 lg:col-span-2">
        <p class="text-[11px] text-ink-3">保存后立即生效</p>
        <button type="submit" class="st-btn st-btn--primary" :disabled="saving">
          <Save class="h-4 w-4" />
          {{ saving ? "保存中..." : "保存设置" }}
        </button>
      </div>
    </form>

    <div class="st-settings-grid">
      <!-- Alert webhook -->
      <section class="st-card p-5 sm:p-6 lg:col-span-2">
        <div class="flex flex-wrap items-start justify-between gap-4">
          <div class="flex items-start gap-3">
            <div
              class="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl bg-warn-soft text-warn"
            >
              <Bell class="h-4 w-4" />
            </div>
            <div>
              <h3 class="font-display text-[0.95rem] font-semibold text-ink">告警通知</h3>
              <p class="mt-0.5 max-w-xl text-xs leading-relaxed text-ink-3">
                设置 <code class="st-code">ALERT_WEBHOOK_URL</code> 后，节点自动暂停、检测失败、全部后端不可用或恢复时发送通知；
                <code class="st-code">ALERT_WEBHOOK_TYPE</code> 可选
                <code class="st-code">generic</code> / <code class="st-code">feishu</code> /
                <code class="st-code">wecom</code> / <code class="st-code">telegram</code>，
                Telegram 另需 <code class="st-code">ALERT_TELEGRAM_CHAT_ID</code>；同一事件在
                <code class="st-code">ALERT_COOLDOWN_SEC</code>（默认 300 秒）内不重复发送。
              </p>
            </div>
          </div>
          <button
            type="button"
            class="st-btn st-btn--quiet st-btn--sm shrink-0"
            :disabled="alertTesting"
            @click="sendTestAlert"
          >
            <Bell class="h-3.5 w-3.5" />
            {{ alertTesting ? "发送中..." : "发送测试告警" }}
          </button>
        </div>
      </section>

      <!-- Admin password -->
      <section class="st-card p-5 sm:p-6 lg:col-span-2">
        <div class="flex flex-wrap items-start justify-between gap-4">
          <div class="flex items-start gap-3">
            <div
              class="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl bg-brand-soft text-brand-text"
            >
              <ShieldCheck class="h-4 w-4" />
            </div>
            <div>
              <h3 class="font-display text-[0.95rem] font-semibold text-ink">管理密码</h3>
              <p class="mt-0.5 text-xs leading-relaxed text-ink-3">
                修改后台登录密码；保存后其他设备的登录会话会失效
              </p>
            </div>
          </div>
          <button
            type="button"
            class="st-btn st-btn--primary st-btn--sm shrink-0"
            :disabled="changingPassword || !currentPassword || !newPassword || !confirmPassword"
            @click="changePassword"
          >
            {{ changingPassword ? "修改中..." : "修改密码" }}
          </button>
        </div>
        <div class="mt-5 grid grid-cols-1 gap-4 border-t border-line pt-5 sm:grid-cols-3">
          <div>
            <label class="st-label">当前密码</label>
            <input
              v-model="currentPassword"
              type="password"
              autocomplete="current-password"
              class="field mono"
              placeholder="当前登录密码"
            />
          </div>
          <div>
            <label class="st-label">新密码</label>
            <input
              v-model="newPassword"
              type="password"
              autocomplete="new-password"
              class="field mono"
              placeholder="至少 8 个字符"
            />
          </div>
          <div>
            <label class="st-label">确认新密码</label>
            <input
              v-model="confirmPassword"
              type="password"
              autocomplete="new-password"
              class="field mono"
              placeholder="再次输入新密码"
            />
          </div>
        </div>
        <p class="st-hint mt-3">
          首次启动未设置 ADMIN_PASSWORD 时，随机密码会输出在容器日志中；修改后密码以加盐哈希保存在数据库，重启后保持不变。
        </p>
      </section>

      <!-- Config export/import -->
      <section class="st-card p-5 sm:p-6">
        <div class="flex items-start gap-3">
          <div
            class="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl border border-line bg-soft text-ink-2"
          >
            <FileJson class="h-4 w-4" />
          </div>
          <div class="min-w-0 flex-1">
            <h3 class="font-display text-[0.95rem] font-semibold text-ink">配置导入导出</h3>
            <p class="mt-0.5 text-xs leading-relaxed text-ink-3">
              导出或导入节点、设置和黑名单；导入按后端地址合并，缺失的 Token 保留原值
            </p>
            <div class="mt-4 flex flex-wrap items-center gap-3 border-t border-line pt-4">
              <label class="flex items-center gap-2.5 text-xs text-ink-2">
                <UiSwitch v-model="includeSecrets" label="同时导出访问 Token" />
                同时导出访问 Token（敏感）
              </label>
              <div class="ml-auto flex flex-wrap items-center gap-2">
                <button
                  type="button"
                  class="st-btn st-btn--quiet st-btn--sm"
                  :disabled="exporting"
                  @click="exportConfig"
                >
                  <Download class="h-3.5 w-3.5" />
                  {{ exporting ? "导出中..." : "导出配置" }}
                </button>
                <button
                  type="button"
                  class="st-btn st-btn--primary st-btn--sm"
                  :disabled="importing"
                  @click="chooseImportFile"
                >
                  <Upload class="h-3.5 w-3.5" />
                  {{ importing ? "导入中..." : "导入配置" }}
                </button>
                <input
                  ref="fileInput"
                  type="file"
                  accept="application/json,.json"
                  class="hidden"
                  @change="importFile"
                />
              </div>
            </div>
          </div>
        </div>
      </section>

      <!-- Backend pool info -->
      <section v-if="pool" class="st-card space-y-3 p-5 text-xs sm:p-6">
        <div class="flex items-start gap-3">
          <div
            class="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl border border-line bg-soft text-ink-2"
          >
            <Server class="h-4 w-4" />
          </div>
          <div class="min-w-0 flex-1">
            <div class="flex items-center justify-between gap-2">
              <h3 class="font-display text-[0.95rem] font-semibold text-ink">后端节点信息</h3>
              <span class="st-pill">{{ pool.summary.healthy }}/{{ pool.summary.enabled }} 在线</span>
            </div>
            <div class="mt-4 space-y-2 border-t border-line pt-4">
              <div
                v-for="b in pool.items"
                :key="b.id"
                class="flex items-center justify-between gap-3"
              >
                <div class="min-w-0">
                  <div class="flex items-center gap-2">
                    <span class="font-medium text-ink">{{ b.name }}</span>
                    <span class="st-pill h-5 px-2 text-[10px]">权重 {{ b.weight }}</span>
                  </div>
                  <div class="mono mt-0.5 truncate text-[11px] text-ink-3">{{ b.url }}</div>
                </div>
                <span class="shrink-0 text-ink-2">
                  {{ b.hasToken ? "Token 已配置" : "未配置 Token" }}
                </span>
              </div>
            </div>
            <p class="mt-3 text-[11px] text-ink-3">
              Token 仅保存在服务端；设置 <code class="st-code">GUARD_SECRET_KEY</code> 后加密存储
            </p>
          </div>
        </div>
      </section>

      <!-- Admin audit log -->
      <section class="st-card overflow-hidden lg:col-span-2">
        <div class="flex items-center justify-between gap-3 px-5 pt-5 pb-4 sm:px-6">
          <div>
            <h3 class="font-display text-[0.95rem] font-semibold text-ink">操作记录</h3>
            <p class="mt-0.5 text-xs text-ink-3">最近 20 条管理员操作记录</p>
          </div>
          <button
            type="button"
            class="st-btn st-btn--quiet st-btn--sm"
            :disabled="auditLoading"
            @click="loadAudit"
          >
            <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': auditLoading }" />
            刷新
          </button>
        </div>
        <div class="overflow-x-auto border-t border-line">
          <table class="st-table w-full">
            <thead>
              <tr>
                <th>时间</th>
                <th>操作</th>
                <th class="hidden md:table-cell">操作对象</th>
                <th>详情</th>
                <th class="hidden lg:table-cell">来源 IP</th>
              </tr>
            </thead>
            <tbody>
              <tr v-for="item in auditItems" :key="item.id">
                <td class="mono text-[11px] whitespace-nowrap text-ink-3">
                  {{ formatTime(item.ts) }}
                </td>
                <td class="whitespace-nowrap">
                  <span class="st-pill" :class="auditTone(item.action)">
                    {{ auditLabel(item.action) }}
                  </span>
                </td>
                <td class="mono hidden max-w-[180px] truncate text-[11px] text-ink-2 md:table-cell" :title="item.target">
                  {{ item.target || "—" }}
                </td>
                <td class="max-w-[260px] truncate text-ink-2" :title="item.detail">
                  {{ item.detail || "—" }}
                </td>
                <td class="mono hidden text-[11px] whitespace-nowrap text-ink-3 lg:table-cell">
                  {{ item.ip }}
                </td>
              </tr>
              <tr v-if="!auditLoading && auditItems.length === 0">
                <td colspan="5" class="!p-0">
                  <EmptyState title="暂无操作记录" />
                </td>
              </tr>
            </tbody>
          </table>
        </div>
      </section>
    </div>
  </div>
</template>
