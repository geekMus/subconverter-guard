<script setup lang="ts">
import type { AuditLogRecord } from "@shared/types";
import { Bell, Download, FileJson, RefreshCw, ShieldAlert, ShieldCheck, Upload } from "lucide-vue-next";
import { computed, onMounted, ref } from "vue";
import { api } from "../api";
import { formatTime } from "../format";
import ConfirmDialog from "./ui/ConfirmDialog.vue";
import EmptyState from "./ui/EmptyState.vue";
import UiButton from "./ui/UiButton.vue";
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
const includeSecrets = ref(false);
const exporting = ref(false);
const importing = ref(false);
const fileInput = ref<HTMLInputElement | null>(null);
const pendingImport = ref<Record<string, unknown> | null>(null);
const pendingImportName = ref("");

const auditItems = ref<AuditLogRecord[]>([]);
const auditLoading = ref(false);

const importMessage = computed(() => {
  const data = pendingImport.value;
  if (!data) return "";
  const backendCount = Array.isArray(data.backends) ? data.backends.length : 0;
  const blacklistCount = Array.isArray(data.blacklist) ? data.blacklist.length : 0;
  return `文件「${pendingImportName.value}」包含 ${backendCount} 个后端节点${blacklistCount > 0 ? `、${blacklistCount} 条黑名单规则` : ""}。导入会覆盖当前设置与黑名单，后端节点按地址合并，是否继续？`;
});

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
    emit("notify", problem, "err");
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
  void loadAudit();
});
</script>

<template>
  <div class="st-page">
    <div class="st-settings-grid">
      <section class="st-card st-settings-section">
        <header class="st-settings-section-head">
          <div class="st-settings-head-main">
            <span class="st-head-icon st-head-icon--amber"><Bell class="h-3.5 w-3.5" /></span>
            <h3>告警通知</h3>
          </div>
        </header>
        <div class="st-settings-section-body space-y-4">
          <p class="st-hint">Webhook 由 <code class="st-code">ALERT_WEBHOOK_URL</code> 配置，<code class="st-code">ALERT_WEBHOOK_TYPE</code> 支持 generic / feishu / wecom / telegram（Telegram 需 <code class="st-code">ALERT_TELEGRAM_CHAT_ID</code>）。</p>
          <div class="flex justify-end">
            <UiButton :disabled="alertTesting" @click="sendTestAlert" variant="quiet" size="sm">
              <Bell class="h-3.5 w-3.5" />
              {{ alertTesting ? "发送中..." : "发送测试告警" }}
            </UiButton>
          </div>
        </div>
      </section>

      <section class="st-card st-settings-section">
        <header class="st-settings-section-head">
          <div class="st-settings-head-main">
            <span class="st-head-icon st-head-icon--green"><FileJson class="h-3.5 w-3.5" /></span>
            <h3>配置导入导出</h3>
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
              <UiButton :disabled="exporting" @click="exportConfig" variant="quiet" size="sm">
                <Download class="h-3.5 w-3.5" />
                {{ exporting ? "导出中..." : "导出配置" }}
              </UiButton>
              <UiButton :disabled="importing" @click="chooseImportFile" variant="primary" size="sm">
                <Upload class="h-3.5 w-3.5" />
                {{ importing ? "导入中..." : "导入配置" }}
              </UiButton>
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
          <div class="st-settings-head-main">
            <span class="st-head-icon st-head-icon--rose"><ShieldCheck class="h-3.5 w-3.5" /></span>
            <h3>管理密码</h3>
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
          <div class="flex flex-wrap items-center justify-between gap-3">
            <p class="st-hint !mt-0 max-w-2xl">
              首次启动未设置 ADMIN_PASSWORD 时，随机密码会输出在容器日志中；修改后密码以加盐哈希保存在数据库，重启后保持不变。
            </p>
            <UiButton type="submit" :disabled="changingPassword || !currentPassword || !newPassword || !confirmPassword" variant="primary" size="sm" class="shrink-0">
              {{ changingPassword ? "修改中..." : "修改密码" }}
            </UiButton>
          </div>
        </form>
      </section>
    </div>

      <section class="st-card st-settings-section overflow-hidden lg:col-span-2">
        <header class="st-settings-section-head">
          <div class="min-w-0 flex-1">
            <div class="flex items-center justify-between gap-3">
              <div class="st-settings-head-main">
                <span class="st-head-icon st-head-icon--violet"><ShieldAlert class="h-3.5 w-3.5" /></span>
                <h3>操作记录</h3>
              </div>
              <UiButton :disabled="auditLoading" @click="loadAudit" variant="quiet" size="sm" class="shrink-0">
                <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': auditLoading }" />
                刷新
              </UiButton>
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
