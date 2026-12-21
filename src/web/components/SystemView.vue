<script setup lang="ts">
import type { AlertSettingsInput, AlertSettingsView, AuditLogRecord } from "@shared/types";
import type { UploadFile } from "element-plus";
import { Bell, Download, FileJson, RefreshCw, ShieldAlert, ShieldCheck, Upload } from "lucide-vue-next";
import { computed, onMounted, reactive, ref } from "vue";
import { api } from "../api";
import { copyToClipboard } from "../clipboard";
import { formatTime } from "../format";
import { ensureIpGeo, ipGeoText } from "../ipGeo";
import { useTablePageSize } from "../tablePageSize";
import StoragePanel from "./StoragePanel.vue";
import ConfirmDialog from "./ui/ConfirmDialog.vue";
import DataTable from "./ui/DataTable.vue";
import EmptyState from "./ui/EmptyState.vue";
import type { DataTableColumn } from "./ui/dataTable";
import UiButton from "./ui/UiButton.vue";
import UiPageLoading from "./ui/UiPageLoading.vue";
import UiPagination from "./ui/UiPagination.vue";
import UiSelect from "./ui/UiSelect.vue";
import UiSwitch from "./ui/UiSwitch.vue";

const emit = defineEmits<{
  notify: [msg: string, tone?: "ok" | "err"];
  configImported: [];
}>();

const currentPassword = ref("");
const newPassword = ref("");
const confirmPassword = ref("");
const changingPassword = ref(false);

const alertTesting = ref(false);
const alertSettings = ref<AlertSettingsView | null>(null);
const alertSaving = ref(false);
const alertEditing = ref(false);
const alertForm = reactive<AlertSettingsInput>({
  webhookUrl: "",
  webhookType: "generic",
  telegramChatId: "",
  cooldownSec: 300,
});
const ALERT_TYPE_OPTIONS = [
  { value: "generic", label: "generic" },
  { value: "feishu", label: "飞书" },
  { value: "wecom", label: "企业微信" },
  { value: "telegram", label: "Telegram" },
];
const includeSecrets = ref(false);
const exporting = ref(false);
const importing = ref(false);
const pendingImport = ref<Record<string, unknown> | null>(null);
const pendingImportName = ref("");

const auditColumns: DataTableColumn<AuditLogRecord>[] = [
  { key: "time", label: "时间", tdClass: "mono text-[11px] whitespace-nowrap text-ink-3" },
  { key: "action", label: "操作", tdClass: "whitespace-nowrap" },
  {
    key: "target",
    label: "操作对象",
    thClass: "hidden md:table-cell",
    tdClass: "mono hidden max-w-[180px] truncate text-[11px] text-ink-2 md:table-cell",
  },
  {
    key: "detail",
    label: "详情",
    thClass: "hidden sm:table-cell",
    tdClass: "hidden max-w-[260px] truncate text-ink-2 sm:table-cell",
  },
  {
    key: "ip",
    label: "来源 IP",
    thClass: "hidden xl:table-cell",
    tdClass: "hidden text-[11px] xl:table-cell",
  },
];

const auditItems = ref<AuditLogRecord[]>([]);
const auditTotal = ref(0);
const auditPage = ref(1);
const auditPageSize = useTablePageSize();
const auditLoading = ref(false);
const auditError = ref("");
const ready = ref(false);

const totpLoaded = ref(false);
const totpEnabled = ref(false);
const totpSetup = ref<{ secret: string; otpauthUri: string } | null>(null);
const totpCode = ref("");
const totpEnabling = ref(false);
const totpDisablePassword = ref("");
const totpDisableCode = ref("");
const totpDisabling = ref(false);

async function loadTotp() {
  try {
    const res = await api.totpStatus();
    totpEnabled.value = res.enabled;
  } catch {
    // TOTP status is non-critical for the rest of the system page.
  } finally {
    totpLoaded.value = true;
  }
}

async function startTotpSetup() {
  if (totpEnabling.value) return;
  try {
    totpSetup.value = await api.totpSetup();
    totpCode.value = "";
  } catch (err) {
    emit("notify", `生成两步验证密钥失败：${err instanceof Error ? err.message : "未知错误"}`, "err");
  }
}

function cancelTotpSetup() {
  if (totpEnabling.value) return;
  totpSetup.value = null;
  totpCode.value = "";
}

async function enableTotp() {
  const code = totpCode.value.trim();
  if (!/^\d{6}$/.test(code)) {
    emit("notify", "请输入 6 位数字验证码", "err");
    return;
  }
  totpEnabling.value = true;
  try {
    await api.totpEnable(code);
    totpEnabled.value = true;
    totpSetup.value = null;
    totpCode.value = "";
    emit("notify", "两步验证已启用", "ok");
    await loadAudit();
  } catch (err) {
    emit("notify", `启用两步验证失败：${err instanceof Error ? err.message : "未知错误"}`, "err");
  } finally {
    totpEnabling.value = false;
  }
}

async function disableTotp() {
  const current = totpDisablePassword.value.trim();
  const code = totpDisableCode.value.trim();
  if (!current) {
    emit("notify", "请输入当前管理密码", "err");
    return;
  }
  if (!/^\d{6}$/.test(code)) {
    emit("notify", "请输入 6 位数字验证码", "err");
    return;
  }
  totpDisabling.value = true;
  try {
    await api.totpDisable(current, code);
    totpEnabled.value = false;
    totpDisablePassword.value = "";
    totpDisableCode.value = "";
    emit("notify", "两步验证已关闭", "ok");
    await loadAudit();
  } catch (err) {
    emit("notify", `关闭两步验证失败：${err instanceof Error ? err.message : "未知错误"}`, "err");
  } finally {
    totpDisabling.value = false;
  }
}

async function copyTotpText(text: string, label: string) {
  try {
    await copyToClipboard(text);
    emit("notify", `${label}已复制到剪贴板`, "ok");
  } catch {
    emit("notify", "复制失败，请手动选中复制", "err");
  }
}

function hasImportableConfig(data: Record<string, unknown>): boolean {
  return (
    Array.isArray(data.backends) ||
    Array.isArray(data.blacklist) ||
    (data.routing !== undefined && data.routing !== null) ||
    (data.settings !== undefined && data.settings !== null) ||
    (data.alerts !== undefined && data.alerts !== null)
  );
}

const importMessage = computed(() => {
  const data = pendingImport.value;
  if (!data) return "";
  const parts: string[] = [];
  const effects: string[] = [];
  if (Array.isArray(data.backends)) {
    parts.push(`${data.backends.length} 个后端节点`);
    effects.push("后端节点按地址合并（文件未包含的现有节点会删除，缺失 Token 保留）");
  }
  if (Array.isArray(data.blacklist)) {
    parts.push(`${data.blacklist.length} 条黑名单规则`);
    effects.push("黑名单按类型和内容合并（不会删除未列出的规则）");
  }
  const hasRouting = data.routing !== undefined && data.routing !== null;
  const hasSettings = data.settings !== undefined && data.settings !== null;
  const hasAlerts = data.alerts !== undefined && data.alerts !== null;
  const overrides: string[] = [];
  if (hasRouting) {
    parts.push("分配与缓存设置");
    overrides.push("分配与缓存设置");
  }
  if (hasSettings) {
    parts.push("防护设置");
    overrides.push("防护设置");
  }
  if (hasAlerts) {
    parts.push("告警通知配置");
    overrides.push("告警通知配置");
  }
  if (overrides.length > 0) effects.push(`${overrides.join("、")}会覆盖当前值`);
  return `文件「${pendingImportName.value}」包含 ${parts.join("、")}。导入后${effects.join("；")}。是否继续？`;
});

function validatePasswordChange(): string | null {
  const current = currentPassword.value.trim();
  const next = newPassword.value.trim();
  const confirm = confirmPassword.value.trim();
  if (!current) return "请输入当前密码";
  if (next.length < 8) return "新密码至少需要 8 个字符";
  if (next.length > 128) return "新密码不能超过 128 个字符";
  if (next !== confirm) return "两次输入的新密码不一致";
  if (next === current) return "新密码不能与当前密码相同";
  return null;
}

async function changePassword() {
  if (changingPassword.value) return;
  const problem = validatePasswordChange();
  if (problem) {
    emit("notify", problem, "err");
    return;
  }
  changingPassword.value = true;
  try {
    await api.changePassword(currentPassword.value, newPassword.value.trim());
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

function applyAlertSettings(view: AlertSettingsView) {
  alertForm.webhookUrl = view.webhookUrl;
  alertForm.webhookType = view.webhookType || "generic";
  alertForm.telegramChatId = view.telegramChatId || "";
  alertForm.cooldownSec = view.cooldownSec || 300;
}

async function loadAlertSettings() {
  try {
    const view = await api.alertSettings();
    alertSettings.value = view;
    applyAlertSettings(view);
  } catch {
    // Alert settings are non-critical for the rest of the system page.
  }
}

function editAlertSettings() {
  if (alertSettings.value) applyAlertSettings(alertSettings.value);
  alertEditing.value = true;
}

function cancelAlertEdit() {
  if (alertSettings.value) applyAlertSettings(alertSettings.value);
  alertEditing.value = false;
}

async function saveAlertSettings() {
  if (alertSaving.value) return;
  alertSaving.value = true;
  try {
    const res = await api.saveAlertSettings({
      ...alertForm,
      webhookUrl: alertForm.webhookUrl.trim(),
      telegramChatId: alertForm.telegramChatId.trim(),
      cooldownSec: Number(alertForm.cooldownSec) || 300,
    });
    alertSettings.value = res;
    applyAlertSettings(res);
    alertEditing.value = false;
    emit("notify", res.configured ? "告警配置已保存并生效" : "已关闭告警通知", "ok");
    await loadAudit();
  } catch (err) {
    emit("notify", `保存告警配置失败：${err instanceof Error ? err.message : "未知错误"}`, "err");
  } finally {
    alertSaving.value = false;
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
    link.download = "subgate-config.json";
    link.click();
    setTimeout(() => URL.revokeObjectURL(url), 1000);
    emit("notify", "配置已导出到文件", "ok");
  } catch (err) {
    emit("notify", `导出失败：${err instanceof Error ? err.message : "未知错误"}`, "err");
  } finally {
    exporting.value = false;
  }
}

async function handleImportChange(uploadFile: UploadFile) {
  const file = uploadFile.raw;
  if (!file) return;
  try {
    const parsed = JSON.parse(await file.text()) as unknown;
    if (parsed === null || typeof parsed !== "object" || Array.isArray(parsed)) {
      throw new Error("配置文件必须是 JSON 对象");
    }
    const record = parsed as Record<string, unknown>;
    if (!hasImportableConfig(record)) {
      throw new Error("配置文件中没有可导入的配置项");
    }
    pendingImport.value = record;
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
    emit(
      "notify",
      `配置导入成功（${res.importedBackends} 个后端节点${res.alertsImported ? "，告警配置已更新" : ""}）`,
      "ok",
    );
    emit("configImported");
    await loadAlertSettings();
    await loadAudit();
  } catch (err) {
    emit("notify", `导入失败：${err instanceof Error ? err.message : "未知错误"}`, "err");
  } finally {
    importing.value = false;
  }
}

function exportAudit(format: "csv" | "json") {
  window.location.assign(api.auditExportUrl(format));
}

async function loadAudit(targetPage = auditPage.value) {
  const requestedPage = Math.max(1, targetPage);
  auditLoading.value = true;
  auditError.value = "";
  try {
    const res = await api.audit(requestedPage, auditPageSize.value);
    const maxPage = Math.max(1, Math.ceil(res.total / Math.max(1, auditPageSize.value)));
    if (res.items.length === 0 && res.total > 0 && requestedPage > maxPage) {
      await loadAudit(maxPage);
      return;
    }
    auditItems.value = res.items;
    auditTotal.value = res.total;
    auditPage.value = requestedPage;
    void ensureIpGeo(res.items.map((item) => item.ip));
  } catch (err) {
    auditItems.value = [];
    auditTotal.value = 0;
    auditError.value = err instanceof Error ? err.message : "未知错误";
  } finally {
    auditLoading.value = false;
  }
}

function onAuditPageChange(next: number) {
  if (next === auditPage.value) return;
  void loadAudit(next);
}

function onAuditPageSizeChange(next: number) {
  auditPageSize.value = next;
  auditPage.value = 1;
  void loadAudit(1);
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
  "alert.test": "测试告警",
  "login.success": "登录成功",
  "login.failure": "登录失败",
  "login.blocked": "登录次数受限",
  "logs.clear": "清空请求日志",
  "logs.prune": "清理过期日志",
  "storage.cleanup": "清理存储数据",
  "security.totp.enable": "启用两步验证",
  "security.totp.disable": "关闭两步验证",
  "subscription.snapshot.download": "下载订阅快照",
  "subscription.snapshot.delete": "删除订阅快照",
};

function auditLabel(action: string): string {
  return AUDIT_ACTION_LABELS[action] ?? action;
}

function auditTone(action: string): string {
  if (action.includes("delete") || action.includes("failure") || action.includes("blocked")) {
    return "st-pill--danger";
  }
  if (
    action.includes("create") ||
    action.includes("import") ||
    action === "login.success" ||
    action === "security.totp.enable"
  ) {
    return "st-pill--ok";
  }
  if (action === "security.totp.disable") return "st-pill--warn";
  if (
    action.includes("update") ||
    action.includes("purge") ||
    action === "storage.cleanup" ||
    action.startsWith("logs.")
  ) {
    return "st-pill--accent";
  }
  return "";
}

function forwardNotify(msg: string, tone?: "ok" | "err") {
  emit("notify", msg, tone);
}

async function initialize() {
  await Promise.allSettled([loadAudit(), loadTotp(), loadAlertSettings()]);
  ready.value = true;
}

onMounted(() => {
  void initialize();
});
</script>

<template>
  <div class="st-page">
    <UiPageLoading v-if="!ready" label="正在加载系统信息..." />
    <template v-else>
    <div class="st-settings-grid">
      <section id="system-alerts" class="st-card st-settings-section">
        <header class="st-settings-section-head">
          <div class="st-settings-head-main">
            <span class="st-head-icon st-head-icon--amber"><Bell class="h-3.5 w-3.5" /></span>
            <h3>告警通知</h3>
          </div>
          <el-tag
            v-if="alertSettings"
            class="st-pill"
            :class="alertSettings.configured ? 'st-pill--ok' : 'st-pill--warn'"
          >
            {{ alertSettings.configured ? "已启用" : "未配置" }}
          </el-tag>
        </header>
        <div class="st-settings-section-body space-y-3">
          <template v-if="!alertEditing">
            <template v-if="alertSettings?.configured">
              <p class="mono truncate text-[11px] text-ink-2" :title="alertSettings.webhookUrl">
                {{ alertSettings.webhookUrl }}
              </p>
              <p class="st-hint !mt-0">
                类型 {{ alertSettings.webhookType }} · 冷却 {{ alertSettings.cooldownSec }} 秒
                <template v-if="alertSettings.webhookType === 'telegram' && alertSettings.telegramChatId">
                  · Chat ID 已配置
                </template>
              </p>
            </template>
            <p v-else class="st-hint !mt-0">
              尚未配置告警通知。可点击「编辑配置」填写 Webhook 地址，保存后立即生效；环境变量
              <code class="st-code">ALERT_WEBHOOK_URL</code> 只作为初始默认值。
            </p>
            <div class="flex flex-wrap justify-end gap-2">
              <UiButton @click="editAlertSettings" variant="quiet" size="sm">编辑配置</UiButton>
              <UiButton
                :disabled="alertTesting || !alertSettings?.configured"
                @click="sendTestAlert"
                variant="quiet"
                size="sm"
              >
                <Bell class="h-3.5 w-3.5" />
                {{ alertTesting ? "发送中..." : "发送测试告警" }}
              </UiButton>
            </div>
          </template>
          <form v-else class="space-y-3" @submit.prevent="saveAlertSettings">
            <div>
              <label class="st-label">Webhook 地址</label>
              <el-input
                v-model="alertForm.webhookUrl"
                placeholder="https://example.com/webhook"
                class="mono"
              />
              <p class="st-hint">支持通用 Webhook、飞书、企业微信与 Telegram；保存后立即生效，留空表示关闭告警。</p>
            </div>
            <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
              <div>
                <label class="st-label">告警类型</label>
                <UiSelect v-model="alertForm.webhookType" :options="ALERT_TYPE_OPTIONS" aria-label="告警类型" />
              </div>
              <div>
                <label class="st-label">同类告警冷却（秒）</label>
                <el-input-number
                  v-model="alertForm.cooldownSec"
                  :min="10"
                  :max="86400"
                  class="st-el-number mono"
                />
                <p class="st-hint">同一类告警在冷却时间内不会重复发送</p>
              </div>
            </div>
            <div v-if="alertForm.webhookType === 'telegram'">
              <label class="st-label">Telegram Chat ID</label>
              <el-input
                v-model="alertForm.telegramChatId"
                placeholder="例如 123456789"
                class="mono"
              />
            </div>
            <div class="flex flex-wrap justify-end gap-2">
              <UiButton type="button" :disabled="alertSaving" variant="quiet" size="sm" @click="cancelAlertEdit">
                取消
              </UiButton>
              <UiButton type="submit" :loading="alertSaving" variant="primary" size="sm">
                {{ alertSaving ? "保存中..." : "保存并生效" }}
              </UiButton>
            </div>
          </form>
        </div>
      </section>

      <section id="system-config" class="st-card st-settings-section">
        <header class="st-settings-section-head">
          <div class="st-settings-head-main">
            <span class="st-head-icon st-head-icon--green"><FileJson class="h-3.5 w-3.5" /></span>
            <h3>配置导入导出</h3>
          </div>
        </header>
        <div class="st-settings-section-body space-y-4">
          <p class="st-hint !mt-0">
            导入按后端地址合并，缺失的 Token 保留原值；请确认文件来源可信。
          </p>
          <div class="flex flex-wrap items-center gap-3">
            <label class="flex items-center gap-2.5 text-xs text-ink-2">
              <UiSwitch v-model="includeSecrets" label="同时导出访问 Token 与告警配置" />
              同时导出访问 Token 与告警配置（敏感）
            </label>
            <div class="ml-auto flex flex-wrap items-center gap-2">
              <UiButton :disabled="exporting" @click="exportConfig" variant="quiet" size="sm">
                <Download class="h-3.5 w-3.5" />
                {{ exporting ? "导出中..." : "导出配置" }}
              </UiButton>
              <el-upload
                :auto-upload="false"
                :show-file-list="false"
                accept="application/json,.json"
                :on-change="handleImportChange"
              >
                <UiButton :disabled="importing" variant="primary" size="sm">
                  <Upload class="h-3.5 w-3.5" />
                  {{ importing ? "导入中..." : "导入配置" }}
                </UiButton>
              </el-upload>
            </div>
          </div>
        </div>
      </section>

      <section id="system-account" class="st-card st-settings-section lg:col-span-2">
        <header class="st-settings-section-head">
          <div class="st-settings-head-main">
            <span class="st-head-icon st-head-icon--rose"><ShieldCheck class="h-3.5 w-3.5" /></span>
            <h3>管理密码</h3>
          </div>
        </header>
        <form class="st-settings-section-body space-y-4" @submit.prevent="changePassword">
          <div class="grid grid-cols-1 gap-4 sm:grid-cols-3">
            <div>
              <label class="st-label">当前密码</label>
              <el-input
                v-model="currentPassword"
                type="password"
                show-password
                autocomplete="current-password"
                class="mono"
                placeholder="当前登录密码"
              />
            </div>
            <div>
              <label class="st-label">新密码</label>
              <el-input
                v-model="newPassword"
                type="password"
                show-password
                autocomplete="new-password"
                class="mono"
                placeholder="至少 8 个字符"
              />
            </div>
            <div>
              <label class="st-label">确认新密码</label>
              <el-input
                v-model="confirmPassword"
                type="password"
                show-password
                autocomplete="new-password"
                class="mono"
                placeholder="再次输入新密码"
              />
            </div>
          </div>
          <div class="flex flex-wrap items-center justify-between gap-3">
            <p class="st-hint !mt-0 max-w-2xl">
              未设置 ADMIN_PASSWORD 时，初始随机密码会输出在容器日志中；忘记密码可执行 <code class="st-code">subgate set-admin-password</code> 重置。
            </p>
            <UiButton type="submit" :disabled="changingPassword || !currentPassword || !newPassword || !confirmPassword" variant="primary" size="sm" class="shrink-0">
              {{ changingPassword ? "修改中..." : "修改密码" }}
            </UiButton>
          </div>
        </form>
      </section>

      <section id="system-totp" class="st-card st-settings-section lg:col-span-2">
        <header class="st-settings-section-head">
          <div class="min-w-0 flex-1">
            <div class="flex items-center justify-between gap-3">
              <div class="st-settings-head-main">
                <span class="st-head-icon st-head-icon--green"><ShieldCheck class="h-3.5 w-3.5" /></span>
                <h3>两步验证（TOTP）</h3>
              </div>
              <el-tag v-if="!totpLoaded" class="st-pill">检测中</el-tag>
              <el-tag v-else class="st-pill" :class="totpEnabled ? 'st-pill--ok' : ''">
                {{ totpEnabled ? "已启用" : "未启用" }}
              </el-tag>
            </div>
          </div>
        </header>
        <div class="st-settings-section-body space-y-4">
          <template v-if="totpEnabled">
            <p class="st-hint !mt-0">
              登录时除管理密码外还需输入验证器 App 中的 6 位动态验证码。关闭前需验证当前密码与动态验证码。
            </p>
            <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
              <div>
                <label class="st-label">当前管理密码</label>
                <el-input
                  v-model="totpDisablePassword"
                  type="password"
                  show-password
                  autocomplete="current-password"
                  class="mono"
                  placeholder="当前登录密码"
                />
              </div>
              <div>
                <label class="st-label">验证器 6 位验证码</label>
                <el-input
                  v-model="totpDisableCode"
                  inputmode="numeric"
                  maxlength="6"
                  autocomplete="one-time-code"
                  class="mono"
                  placeholder="请输入 6 位验证码"
                />
              </div>
            </div>
            <div class="flex justify-end">
              <UiButton :disabled="totpDisabling" @click="disableTotp" variant="danger-quiet" size="sm">
                {{ totpDisabling ? "处理中..." : "关闭两步验证" }}
              </UiButton>
            </div>
          </template>
          <template v-else>
            <p class="st-hint !mt-0">
              启用后登录需额外输入验证器中的 6 位动态码；丢失验证器时可在服务端执行
              <code class="st-code">subgate reset-password</code> 重置密码并关闭两步验证。
            </p>
            <template v-if="totpSetup">
              <div class="space-y-2 rounded-field border border-line bg-soft p-3">
                <div class="flex flex-wrap items-center justify-between gap-2">
                  <span class="text-[11px] text-ink-3">密钥（手动添加到验证器）</span>
                  <UiButton @click="copyTotpText(totpSetup.secret, '密钥')" variant="ghost" size="sm">
                    复制密钥
                  </UiButton>
                </div>
                <div class="mono text-ink break-all">{{ totpSetup.secret }}</div>
                <div class="flex flex-wrap items-center justify-between gap-2 pt-2">
                  <span class="text-[11px] text-ink-3">otpauth URI</span>
                  <UiButton @click="copyTotpText(totpSetup.otpauthUri, 'URI')" variant="ghost" size="sm">
                    复制 URI
                  </UiButton>
                </div>
                <div class="mono text-[11px] break-all text-ink-2">{{ totpSetup.otpauthUri }}</div>
              </div>
              <div class="flex flex-wrap items-end gap-2">
                <div class="w-full max-w-[220px]">
                  <label class="st-label">验证器 6 位验证码</label>
                  <el-input
                    v-model="totpCode"
                    inputmode="numeric"
                    maxlength="6"
                    autocomplete="one-time-code"
                    class="mono"
                    placeholder="请输入 6 位验证码"
                  />
                </div>
                <UiButton :disabled="totpEnabling" @click="enableTotp" variant="primary" size="sm">
                  {{ totpEnabling ? "启用中..." : "确认启用" }}
                </UiButton>
                <UiButton :disabled="totpEnabling" @click="cancelTotpSetup" variant="quiet" size="sm">
                  取消
                </UiButton>
              </div>
            </template>
            <div v-else class="flex justify-end">
              <UiButton @click="startTotpSetup" variant="quiet" size="sm">生成两步验证密钥</UiButton>
            </div>
          </template>
        </div>
      </section>

      <StoragePanel @notify="forwardNotify" @cleaned="loadAudit" />

      <section id="system-audit" class="st-card st-settings-section overflow-hidden lg:col-span-2">
        <header class="st-settings-section-head">
          <div class="min-w-0 flex-1">
            <div class="st-settings-head-row flex items-center justify-between gap-3">
              <div class="st-settings-head-main">
                <span class="st-head-icon st-head-icon--violet"><ShieldAlert class="h-3.5 w-3.5" /></span>
                <h3>操作记录</h3>
              </div>
              <div class="st-settings-head-actions flex min-w-0 flex-wrap items-center justify-end gap-1.5">
                <UiButton
                  @click="exportAudit('csv')"
                  variant="quiet"
                  size="sm"
                  title="按时间倒序流式导出全部操作记录 CSV"
                >
                  <Download class="h-3.5 w-3.5" />
                  导出 CSV
                </UiButton>
                <UiButton
                  @click="exportAudit('json')"
                  variant="quiet"
                  size="sm"
                  title="按时间倒序流式导出全部操作记录 JSON"
                >
                  <Download class="h-3.5 w-3.5" />
                  导出 JSON
                </UiButton>
                <UiButton :disabled="auditLoading" @click="loadAudit()" variant="quiet" size="sm" class="shrink-0">
                  <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': auditLoading }" />
                  刷新
                </UiButton>
              </div>
            </div>
          </div>
        </header>
        <DataTable
          class="border-t border-line"
          :columns="auditColumns"
          :rows="auditItems"
          :row-key="(row) => row.id"
          label="操作记录"
          :loading="auditLoading && auditItems.length === 0"
          :skeleton-rows="3"
          :empty="!auditLoading && auditItems.length === 0"
        >
          <template #cell-time="{ row: item }">{{ formatTime(item.ts) }}</template>
          <template #cell-action="{ row: item }">
            <el-tag class="st-pill" :class="auditTone(item.action)">{{ auditLabel(item.action) }}</el-tag>
            <p class="mt-1 max-w-[120px] truncate text-[11px] text-ink-2 sm:hidden" :title="item.detail || item.target">
              {{ item.detail || item.target || "—" }}
            </p>
          </template>
          <template #cell-target="{ row: item }">{{ item.target || "—" }}</template>
          <template #cell-detail="{ row: item }">{{ item.detail || "—" }}</template>
          <template #cell-ip="{ row: item }">
            <div class="mono whitespace-nowrap text-ink-3">{{ item.ip }}</div>
            <div
              v-if="ipGeoText(item.ip)"
              class="mt-0.5 max-w-[220px] truncate text-[10px] text-ink-3"
              :title="ipGeoText(item.ip)"
            >
              {{ ipGeoText(item.ip) }}
            </div>
          </template>
          <template #empty>
            <EmptyState
              :title="auditError ? '加载操作记录失败' : '暂无操作记录'"
              :description="auditError || undefined"
            />
          </template>
        </DataTable>
        <UiPagination
          :total="auditTotal"
          :page="auditPage"
          :page-size="auditPageSize"
          unit="条记录"
          :disabled="auditLoading"
          @update:page="onAuditPageChange"
          @update:page-size="onAuditPageSizeChange"
        />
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
