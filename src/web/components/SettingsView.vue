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
  Server,
  ShieldAlert,
  ShieldCheck,
  Tag,
  Upload,
  Zap,
} from "lucide-vue-next";
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { api } from "../api";
import { useDraft } from "../composables/useDraft";
import { formatBytes, formatClock, formatTime } from "../format";
import ConfirmDialog from "./ui/ConfirmDialog.vue";
import DraftSaveBar from "./ui/DraftSaveBar.vue";
import EmptyState from "./ui/EmptyState.vue";
import UiSwitch from "./ui/UiSwitch.vue";

const props = defineProps<{
  pool: BackendListResponse | null;
  version?: string;
}>();

const emit = defineEmits<{
  notify: [msg: string, tone?: "ok" | "err"];
  configImported: [];
  dirtyChange: [dirty: boolean, count: number];
}>();

const DEFAULT_SETTINGS: RuntimeSettings = {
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
};

interface SettingsFormState extends Omit<RuntimeSettings, "subIdParams"> {
  subIdParamsText: string;
}

function toFormState(settings: RuntimeSettings): SettingsFormState {
  const { subIdParams, ...rest } = settings;
  return { ...rest, subIdParamsText: subIdParams.join(", ") };
}

function toPayload(state: SettingsFormState): RuntimeSettings {
  const { subIdParamsText, ...rest } = state;
  return {
    ...rest,
    subIdParams: subIdParamsText
      .split(",")
      .map((item) => item.trim())
      .filter(Boolean),
  };
}

const SETTINGS_SECTIONS: ReadonlyArray<{
  id: string;
  label: string;
  keys: readonly string[];
}> = [
  {
    id: "settings-security",
    label: "访问防护",
    keys: [
      "rateLimitEnabled",
      "rateLimitMax",
      "rateLimitWindowSec",
      "autoBanEnabled",
      "autoBanThreshold",
      "autoBanDurationMin",
      "subIdRateLimitEnabled",
      "subIdRateLimitMax",
      "subIdRateLimitWindowSec",
    ],
  },
  {
    id: "settings-subscription",
    label: "订阅识别",
    keys: ["subIdParamsText", "subIdRegex"],
  },
  {
    id: "settings-version",
    label: "版本标识",
    keys: ["versionProvider", "versionPrefix", "versionSuffix"],
  },
  {
    id: "settings-data",
    label: "日志与备份",
    keys: [
      "logRetentionDays",
      "logMaxRows",
      "backupEnabled",
      "backupIntervalHours",
      "backupKeep",
    ],
  },
];

const {
  draft: form,
  dirty: settingsDirty,
  dirtyKeys,
  dirtyCount,
  commit: commitSettings,
  reset: resetSettings,
} = useDraft<SettingsFormState>(toFormState(DEFAULT_SETTINGS));

const loadingSettings = ref(true);
const loaded = ref(false);
const loadError = ref("");
const saving = ref(false);
const savedAt = ref("");

const currentPassword = ref("");
const newPassword = ref("");
const confirmPassword = ref("");
const passwordError = ref("");
const changingPassword = ref(false);

const alertTesting = ref(false);
const creatingBackup = ref(false);
const backups = ref<BackupInfo[]>([]);
const includeSecrets = ref(false);
const exporting = ref(false);
const importing = ref(false);
const fileInput = ref<HTMLInputElement | null>(null);
const pendingImport = ref<Record<string, unknown> | null>(null);
const pendingImportName = ref("");

const auditItems = ref<AuditLogRecord[]>([]);
const auditLoading = ref(false);
const logStorage = ref<LogStorageStats | null>(null);

const sectionDirty = computed<Record<string, boolean>>(() => {
  const changed = new Set(dirtyKeys.value);
  return Object.fromEntries(
    SETTINGS_SECTIONS.map((section) => [
      section.id,
      section.keys.some((key) => changed.has(key)),
    ]),
  );
});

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

const importMessage = computed(() => {
  const data = pendingImport.value;
  if (!data) return "";
  const backendCount = Array.isArray(data.backends) ? data.backends.length : 0;
  const blacklistCount = Array.isArray(data.blacklist) ? data.blacklist.length : 0;
  return `文件「${pendingImportName.value}」包含 ${backendCount} 个后端节点${blacklistCount > 0 ? `、${blacklistCount} 条黑名单规则` : ""}。导入会覆盖当前设置与黑名单，后端节点按地址合并，是否继续？`;
});

watch(
  [settingsDirty, dirtyCount],
  ([isDirty, count]) => emit("dirtyChange", isDirty, isDirty ? count : 0),
  { immediate: true },
);

onBeforeUnmount(() => emit("dirtyChange", false, 0));

function scrollToSection(id: string) {
  document.getElementById(id)?.scrollIntoView({ behavior: "smooth", block: "start" });
}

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

async function loadSettings() {
  loadingSettings.value = true;
  loadError.value = "";
  try {
    const settings = await api.getSettings();
    commitSettings(toFormState(settings));
    loaded.value = true;
  } catch (err) {
    const message = err instanceof Error ? err.message : "未知错误";
    loadError.value = message;
    emit("notify", `加载设置失败：${message}`, "err");
  } finally {
    loadingSettings.value = false;
  }
}

async function save() {
  if (saving.value || !settingsDirty.value) return;
  saving.value = true;
  try {
    const saved = await api.saveSettings(toPayload(form));
    commitSettings(toFormState(saved));
    savedAt.value = formatClock(Date.now());
    emit("notify", "设置已保存并立即生效", "ok");
    void loadLogStorage();
    void loadAudit();
  } catch (err) {
    emit("notify", `保存失败：${err instanceof Error ? err.message : "未知错误"}`, "err");
  } finally {
    saving.value = false;
  }
}

function discardChanges() {
  if (saving.value || !settingsDirty.value) return;
  resetSettings();
  emit("notify", "已放弃未保存的更改", "ok");
}

function clearPasswordError() {
  if (passwordError.value) passwordError.value = "";
}

function validatePasswordChange(): string | null {
  if (!currentPassword.value) return "请输入当前密码";
  if (newPassword.value.length < 8) return "新密码至少需要 8 个字符";
  if (newPassword.value.length > 128) return "新密码不能超过 128 个字符";
  if (newPassword.value !== confirmPassword.value) return "两次输入的新密码不一致";
  if (newPassword.value === currentPassword.value) return "新密码不能与当前密码相同";
  return null;
}

async function changePassword() {
  if (changingPassword.value) return;
  const problem = validatePasswordChange();
  if (problem) {
    passwordError.value = problem;
    return;
  }
  passwordError.value = "";
  changingPassword.value = true;
  try {
    await api.changePassword(currentPassword.value, newPassword.value);
    currentPassword.value = "";
    newPassword.value = "";
    confirmPassword.value = "";
    emit("notify", "管理密码已修改，其他登录会话已失效", "ok");
    await loadAudit();
  } catch (err) {
    const message = err instanceof Error ? err.message : "未知错误";
    passwordError.value = message;
    emit("notify", `修改密码失败：${message}`, "err");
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
  if (creatingBackup.value) return;
  creatingBackup.value = true;
  try {
    const res = await api.createBackup();
    emit("notify", `数据库备份完成：${res.backup.file}`, "ok");
    await loadBackups();
    void loadAudit();
  } catch (err) {
    emit("notify", `备份失败：${err instanceof Error ? err.message : "未知错误"}`, "err");
  } finally {
    creatingBackup.value = false;
  }
}

async function sendTestAlert() {
  if (alertTesting.value) return;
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
  if (exporting.value) return;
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
  input.value = "";
  if (!file) return;
  try {
    const parsed = JSON.parse(await file.text()) as unknown;
    if (parsed === null || typeof parsed !== "object" || Array.isArray(parsed)) {
      throw new Error("配置文件必须是 JSON 对象");
    }
    pendingImport.value = parsed as Record<string, unknown>;
    pendingImportName.value = file.name;
  } catch (err) {
    emit("notify", `读取配置文件失败：${err instanceof Error ? err.message : "文件格式无效"}`, "err");
  }
}

async function confirmImport() {
  const data = pendingImport.value;
  if (!data || importing.value) return;
  importing.value = true;
  try {
    const res = await api.importConfig(data);
    pendingImport.value = null;
    emit("notify", `配置导入成功（${res.importedBackends} 个后端节点）`, "ok");
    emit("configImported");
    await loadSettings();
    await loadAudit();
  } catch (err) {
    emit("notify", `导入失败：${err instanceof Error ? err.message : "未知错误"}`, "err");
  } finally {
    importing.value = false;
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
  void loadSettings();
  void loadLogStorage();
  void loadBackups();
  void loadAudit();
});
</script>

<template>
  <div class="st-page st-settings-page">
    <DraftSaveBar
      :dirty="settingsDirty"
      :dirty-count="dirtyCount"
      :saving="saving"
      :saved-at="savedAt"
      clean-text="所有设置已保存"
      hint="修改设置后，点击右侧「保存设置」或按 Ctrl/⌘ + S 才会生效"
      save-label="保存设置"
      @save="save"
      @reset="discardChanges"
    />

    <nav class="st-settings-nav" aria-label="设置分组">
      <button
        v-for="section in SETTINGS_SECTIONS"
        :key="section.id"
        type="button"
        class="st-settings-nav-item"
        :class="{ 'st-settings-nav-item--dirty': sectionDirty[section.id] }"
        :title="sectionDirty[section.id] ? '该分组有未保存的修改' : '跳转到该设置分组'"
        @click="scrollToSection(section.id)"
      >
        <span v-if="sectionDirty[section.id]" class="st-dot bg-warn" aria-hidden="true" />
        {{ section.label }}
      </button>
    </nav>

    <div
      v-if="loadingSettings && !loaded"
      class="st-card flex items-center justify-center gap-2.5 px-5 py-16 text-xs text-ink-3"
    >
      <span class="st-spinner" />
      正在加载设置...
    </div>

    <div
      v-else-if="loadError && !loaded"
      class="st-card flex flex-col items-center gap-3 px-5 py-14 text-center"
    >
      <p class="text-sm font-medium text-danger">加载设置失败：{{ loadError }}</p>
      <button type="button" class="st-btn st-btn--quiet st-btn--sm" @click="loadSettings">
        <RefreshCw class="h-3.5 w-3.5" />
        重新加载
      </button>
    </div>

    <template v-else>
      <form id="settings-form" class="st-settings-grid" @submit.prevent="save">
        <section id="settings-security" class="st-card st-settings-section lg:col-span-2">
          <header class="st-settings-section-head">
            <div class="st-settings-section-icon"><Zap class="h-4 w-4" /></div>
            <div>
              <h3>访问防护</h3>
              <p>频率限制、自动封禁与按订阅 ID 限流，统一保存后立即生效</p>
            </div>
          </header>
          <div class="st-settings-section-body st-settings-stack">
            <div class="st-settings-block">
              <div class="flex items-start justify-between gap-4">
                <div>
                  <h4 class="st-settings-block-title">频率限制</h4>
                  <p class="st-settings-block-desc">按客户端 IP 限制请求频率，超出返回 429</p>
                </div>
                <div class="flex shrink-0 items-center gap-2.5">
                  <span class="hidden text-[11px] text-ink-3 sm:inline">
                    {{ form.rateLimitEnabled ? "已启用" : "已关闭" }}
                  </span>
                  <UiSwitch v-model="form.rateLimitEnabled" label="启用频率限制" />
                </div>
              </div>
              <div class="mt-4 grid grid-cols-1 gap-4 sm:grid-cols-2">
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
            </div>

            <div class="st-settings-block st-settings-block--divided">
              <div class="flex items-start justify-between gap-4">
                <div>
                  <h4 class="st-settings-block-title">频繁触发后自动封禁</h4>
                  <p class="st-settings-block-desc">达到次数后自动临时拉黑 IP</p>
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
              <div class="mt-4 grid grid-cols-1 gap-4 sm:grid-cols-2">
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
            </div>

            <div class="st-settings-block st-settings-block--divided">
              <div class="flex items-start justify-between gap-4">
                <div>
                  <h4 class="st-settings-block-title">按订阅 ID 限制频率</h4>
                  <p class="st-settings-block-desc">按订阅 ID 单独限制请求频率，超出返回 429</p>
                </div>
                <div class="flex shrink-0 items-center gap-2.5">
                  <span class="hidden text-[11px] text-ink-3 sm:inline">
                    {{ form.subIdRateLimitEnabled ? "已启用" : "已关闭" }}
                  </span>
                  <UiSwitch
                    v-model="form.subIdRateLimitEnabled"
                    label="启用订阅 ID 频率限制"
                  />
                </div>
              </div>
              <div class="mt-4 grid grid-cols-1 gap-4 sm:grid-cols-2">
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
            </div>
          </div>
        </section>

        <section id="settings-subscription" class="st-card st-settings-section">
          <header class="st-settings-section-head">
            <div class="st-settings-section-icon"><Braces class="h-4 w-4" /></div>
            <div>
              <h3>订阅 ID 识别规则</h3>
              <p>从请求参数中识别订阅 ID，用于日志与订阅统计</p>
            </div>
          </header>
          <div class="st-settings-section-body space-y-4">
            <div>
              <label class="st-label">参数名（用英文逗号分隔）</label>
              <input
                v-model="form.subIdParamsText"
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

        <section id="settings-version" class="st-card st-settings-section">
          <header class="st-settings-section-head">
            <div class="st-settings-section-icon"><Tag class="h-4 w-4" /></div>
            <div>
              <h3>公开 /version 标识</h3>
              <p>设置公网 <code class="st-code">/version</code> 的提供者和前后缀</p>
            </div>
          </header>
          <div class="st-settings-section-body space-y-4">
            <div class="grid grid-cols-1 gap-4 sm:grid-cols-3">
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
          </div>
        </section>

        <section id="settings-data" class="st-card st-settings-section lg:col-span-2">
          <header class="st-settings-section-head">
            <div class="st-settings-section-icon"><Database class="h-4 w-4" /></div>
            <div>
              <h3>日志保留与数据备份</h3>
              <p>定时清理过期日志并自动备份数据库；「立即备份」为即时操作</p>
            </div>
          </header>
          <div class="st-settings-section-body">
            <div class="grid grid-cols-1 gap-5 lg:grid-cols-2">
              <div>
                <h4 class="st-settings-block-title">日志保留</h4>
                <div class="mt-4 grid grid-cols-1 gap-4 sm:grid-cols-2">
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
              </div>

              <div class="border-t border-line pt-5 lg:border-t-0 lg:border-l lg:pt-0 lg:pl-5">
                <div class="flex items-start justify-between gap-4">
                  <div>
                    <h4 class="st-settings-block-title">自动备份数据库</h4>
                    <p class="st-settings-block-desc">保存在服务器备份目录</p>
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
      </form>

      <div class="st-settings-divider">
        <span>账户、通知与工具</span>
        <p>以下操作点击后立即生效，不需要保存上方设置</p>
      </div>

      <div class="st-settings-grid">
        <section class="st-card st-settings-section">
          <header class="st-settings-section-head">
            <div class="st-settings-section-icon"><Bell class="h-4 w-4" /></div>
            <div>
              <h3>告警通知</h3>
              <p>节点自动暂停、检测失败或全部后端不可用/恢复时发送通知</p>
            </div>
          </header>
          <div class="st-settings-section-body space-y-4">
            <p class="text-xs leading-relaxed text-ink-3">
              设置 <code class="st-code">ALERT_WEBHOOK_URL</code> 后生效；
              <code class="st-code">ALERT_WEBHOOK_TYPE</code> 可选
              <code class="st-code">generic</code> / <code class="st-code">feishu</code> /
              <code class="st-code">wecom</code> / <code class="st-code">telegram</code>，
              Telegram 另需 <code class="st-code">ALERT_TELEGRAM_CHAT_ID</code>；同一事件在
              <code class="st-code">ALERT_COOLDOWN_SEC</code>（默认 300 秒）内不重复发送。
            </p>
            <div class="flex justify-end">
              <button
                type="button"
                class="st-btn st-btn--quiet st-btn--sm"
                :disabled="alertTesting"
                @click="sendTestAlert"
              >
                <Bell class="h-3.5 w-3.5" />
                {{ alertTesting ? "发送中..." : "发送测试告警" }}
              </button>
            </div>
          </div>
        </section>

        <section class="st-card st-settings-section">
          <header class="st-settings-section-head">
            <div class="st-settings-section-icon"><FileJson class="h-4 w-4" /></div>
            <div>
              <h3>配置导入导出</h3>
              <p>导出或导入节点、设置和黑名单；导入前会二次确认</p>
            </div>
          </header>
          <div class="st-settings-section-body space-y-4">
            <p class="text-xs leading-relaxed text-ink-3">
              导入按后端地址合并，缺失的 Token 保留原值；导入前请确认文件来源可信。
            </p>
            <div class="flex flex-wrap items-center gap-3">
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
        </section>

        <section class="st-card st-settings-section lg:col-span-2">
          <header class="st-settings-section-head">
            <div class="st-settings-section-icon"><ShieldCheck class="h-4 w-4" /></div>
            <div>
              <h3>管理密码</h3>
              <p>修改后台登录密码；修改成功后其他设备的登录会话会立即失效</p>
            </div>
          </header>
          <form class="st-settings-section-body space-y-4" @submit.prevent="changePassword">
            <div class="grid grid-cols-1 gap-4 sm:grid-cols-3">
              <div>
                <label class="st-label">当前密码</label>
                <input
                  v-model="currentPassword"
                  type="password"
                  autocomplete="current-password"
                  class="field mono"
                  placeholder="当前登录密码"
                  @input="clearPasswordError"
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
                  @input="clearPasswordError"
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
                  @input="clearPasswordError"
                />
              </div>
            </div>
            <p
              v-if="passwordError"
              class="rounded-field bg-danger-soft px-3 py-2 text-xs font-medium text-danger"
            >
              {{ passwordError }}
            </p>
            <div class="flex flex-wrap items-center justify-between gap-3">
              <p class="st-hint !mt-0 max-w-2xl">
                首次启动未设置 ADMIN_PASSWORD 时，随机密码会输出在容器日志中；修改后密码以加盐哈希保存在数据库，重启后保持不变。
              </p>
              <button
                type="submit"
                class="st-btn st-btn--primary st-btn--sm shrink-0"
                :disabled="changingPassword || !currentPassword || !newPassword || !confirmPassword"
              >
                {{ changingPassword ? "修改中..." : "修改密码" }}
              </button>
            </div>
          </form>
        </section>
      </div>

      <div class="st-settings-divider">
        <span>系统信息</span>
        <p>只读状态与最近 20 条管理员操作记录</p>
      </div>

      <div class="st-settings-grid">
        <section v-if="pool" class="st-card st-settings-section">
          <header class="st-settings-section-head">
            <div class="st-settings-section-icon"><Server class="h-4 w-4" /></div>
            <div class="min-w-0 flex-1">
              <div class="flex items-center justify-between gap-2">
                <h3>后端节点信息</h3>
                <span class="st-pill">{{ pool.summary.healthy }}/{{ pool.summary.enabled }} 在线</span>
              </div>
              <p>当前后端池概览，节点管理请前往「后端」页面</p>
            </div>
          </header>
          <div class="st-settings-section-body space-y-2">
            <div
              v-for="b in pool.items"
              :key="b.id"
              class="flex items-center justify-between gap-3 rounded-field border border-line bg-soft px-3 py-2.5 text-xs"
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
            <p class="text-[11px] text-ink-3">
              Token 仅保存在服务端；设置 <code class="st-code">GUARD_SECRET_KEY</code> 后加密存储
            </p>
          </div>
        </section>

        <section class="st-card st-settings-section overflow-hidden lg:col-span-2">
          <header class="st-settings-section-head">
            <div class="st-settings-section-icon"><ShieldAlert class="h-4 w-4" /></div>
            <div class="min-w-0 flex-1">
              <div class="flex items-center justify-between gap-3">
                <div>
                  <h3>操作记录</h3>
                  <p>最近 20 条管理员操作记录</p>
                </div>
                <button
                  type="button"
                  class="st-btn st-btn--quiet st-btn--sm shrink-0"
                  :disabled="auditLoading"
                  @click="loadAudit"
                >
                  <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': auditLoading }" />
                  刷新
                </button>
              </div>
            </div>
          </header>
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
    </template>

    <ConfirmDialog
      :open="pendingImport !== null"
      title="导入配置"
      :message="importMessage"
      confirm-label="确认导入"
      :loading="importing"
      tone="primary"
      @update:open="(value) => !value && (pendingImport = null)"
      @confirm="confirmImport"
    />
  </div>
</template>
