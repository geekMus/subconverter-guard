<script setup lang="ts">
import { t } from "@shared/i18n";
import type { AuditLogRecord } from "@shared/types";
import type { UploadFile } from "element-plus";
import { Check, CircleAlert, Copy, Download, ExternalLink, FileJson, Github, RefreshCw, ShieldAlert, ShieldCheck, Star, Unlink, Upload } from "lucide-vue-next";
import { computed, nextTick, onMounted, reactive, ref, watch } from "vue";
import { api } from "../api";
import { copyToClipboard } from "../clipboard";
import { useCopyFeedback } from "../composables/useCopyFeedback";
import { useStarStatus } from "../composables/useStarStatus";
import { formatFullTime, formatTime } from "../format";
import { ensureIpGeo, ipGeoText } from "../ipGeo";
import { useTableColumns } from "../tableColumns";
import { useTablePageSize } from "../tablePageSize";
import StoragePanel from "./StoragePanel.vue";
import ConfirmDialog from "./ui/ConfirmDialog.vue";
import DataTable from "./ui/DataTable.vue";
import EmptyState from "./ui/EmptyState.vue";
import MobileCard from "./ui/MobileCard.vue";
import type { DataTableColumn } from "./ui/dataTable";
import TableColumnFilter from "./ui/TableColumnFilter.vue";
import UiButton from "./ui/UiButton.vue";
import UiPageLoading from "./ui/UiPageLoading.vue";
import UiPagination from "./ui/UiPagination.vue";
import UiSwitch from "./ui/UiSwitch.vue";

const emit = defineEmits<{
  notify: [msg: string, tone?: "ok" | "err"];
  configImported: [];
  passwordChanged: [];
}>()

const { isCopied, markCopied } = useCopyFeedback();;
const {
  starStatus,
  maskSubscriptionUrls,
  subscriptionUrlsMasked,
  isStarVerified,
  loadStarStatus,
  setStarStatus,
  applyMaskState,
  requestOpenStarVerify,
} = useStarStatus();

const updatingMask = ref(false);
const refreshingStar = ref(false);
const resettingStar = ref(false);
const starSession = computed(() => starStatus.value?.session ?? null);
const starRepoUrl = computed(() => `https://github.com/${starStatus.value?.repo || "geekMus/subgate"}`);

async function setMask(masked: boolean) {
  if (updatingMask.value) return;
  updatingMask.value = true;
  try {
    const res = await api.setSubscriptionUrlMask(masked);
    applyMaskState(res.masked, res.effectiveMasked);
    emit(
      "notify",
      res.masked
        ? t("已开启订阅地址脱敏")
        : t("已关闭订阅地址脱敏，现在可查看完整地址"),
      "ok",
    );
  } catch (err) {
    emit("notify", err instanceof Error ? err.message : t("操作失败"), "err");
    void loadStarStatus();
  } finally {
    updatingMask.value = false;
  }
}

function onMaskToggle(nextValue: boolean) {
  if (nextValue) {
    void setMask(true);
    return;
  }
  if (!isStarVerified.value) {
    requestOpenStarVerify(() => {
      void setMask(false);
    });
    return;
  }
  void setMask(false);
}

async function refreshStar() {
  if (refreshingStar.value) return;
  refreshingStar.value = true;
  try {
    const next = await api.starRefresh();
    setStarStatus(next);
    emit("notify", t("验证状态已刷新"), "ok");
  } catch (err) {
    emit("notify", err instanceof Error ? err.message : t("未知错误"), "err");
    void loadStarStatus();
  } finally {
    refreshingStar.value = false;
  }
}

async function resetStar() {
  if (resettingStar.value) return;
  resettingStar.value = true;
  try {
    const next = await api.starReset();
    setStarStatus(next);
    emit("notify", t("已解除 Star 验证"), "ok");
  } catch (err) {
    emit("notify", err instanceof Error ? err.message : t("未知错误"), "err");
  } finally {
    resettingStar.value = false;
  }
}

const currentPassword = ref("");
const newPassword = ref("");
const confirmPassword = ref("");
const changingPassword = ref(false);
const passwordErrors = reactive<Record<string, string>>({});
const passwordFormError = ref("");

function clearErrors(target: Record<string, string>) {
  for (const key of Object.keys(target)) delete target[key];
}

async function scrollToFirstError(scopeId: string) {
  await nextTick();
  const root = document.getElementById(scopeId);
  const target = root?.querySelector<HTMLElement>(".st-field-invalid, .st-field-error");
  if (!target) return;
  target.scrollIntoView({ block: "center", behavior: "smooth" });
}

watch(currentPassword, () => {
  delete passwordErrors.currentPassword;
  passwordFormError.value = "";
});
watch(newPassword, () => {
  delete passwordErrors.newPassword;
  delete passwordErrors.confirmPassword;
  passwordFormError.value = "";
});
watch(confirmPassword, () => {
  delete passwordErrors.confirmPassword;
  passwordFormError.value = "";
});

const includeSecrets = ref(false);
const exporting = ref(false);
const importing = ref(false);
const pendingImport = ref<Record<string, unknown> | null>(null);
const pendingImportName = ref("");

const auditColumnsAll = computed<DataTableColumn<AuditLogRecord>[]>(() => [
  {
    key: "time",
    label: t("时间"),
    fixed: "left",
    width: 144,
    tabletWidth: 128,
    maxWidth: 156,
    grow: 0.05,
    tdClass: "mono text-[11.5px] whitespace-nowrap text-ink-3",
  },
  {
    key: "actor",
    label: t("操作人"),
    width: 120,
    tabletWidth: 110,
    maxWidth: 132,
    grow: 0.03,
    defaultHidden: true,
    tdClass: "whitespace-nowrap text-ink-2",
  },
  {
    key: "action",
    label: t("操作"),
    width: 168,
    tabletWidth: 156,
    maxWidth: 180,
    grow: 0.04,
    tdClass: "whitespace-nowrap",
  },
  {
    key: "target",
    label: t("操作对象"),
    minWidth: 140,
    tabletMinWidth: 120,
    maxWidth: 300,
    grow: 0.6,
    tdClass: "mono min-w-0 text-[11.5px] text-ink-2",
  },
  {
    key: "detail",
    label: t("详情"),
    minWidth: 220,
    tabletMinWidth: 180,
    grow: 3.0,
    tdClass: "min-w-0 text-ink-2",
  },
  {
    key: "ip",
    label: t("来源 IP"),
    minWidth: 150,
    tabletMinWidth: 130,
    maxWidth: 190,
    grow: 0.08,
    defaultHidden: true,
    tdClass: "min-w-0 text-[11.5px]",
  },
]);

const {
  visibleColumns: auditColumns,
  hiddenColumns: auditHiddenColumns,
  toggleColumn: toggleAuditColumn,
  resetColumns: resetAuditColumns,
  isDefaultColumns: auditColumnsDefault,
} = useTableColumns("audit-logs", auditColumnsAll);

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
const totpDisableErrors = reactive<Record<string, string>>({});
const totpCodeError = ref("");

watch(totpCode, () => {
  totpCodeError.value = "";
});
watch(totpDisablePassword, () => {
  delete totpDisableErrors.currentPassword;
});
watch(totpDisableCode, () => {
  delete totpDisableErrors.code;
});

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
    emit(
      "notify",
      t("生成两步验证密钥失败：{reason}", {
        reason: err instanceof Error ? err.message : t("未知错误"),
      }),
      "err",
    );
  }
}

function cancelTotpSetup() {
  if (totpEnabling.value) return;
  totpSetup.value = null;
  totpCode.value = "";
}

async function enableTotp() {
  const code = totpCode.value.trim();
  totpCodeError.value = "";
  if (!/^\d{6}$/.test(code)) {
    totpCodeError.value = t("请输入 6 位验证码");
    await scrollToFirstError("totp-enable-form");
    return;
  }
  totpEnabling.value = true;
  try {
    await api.totpEnable(code);
    totpEnabled.value = true;
    totpSetup.value = null;
    totpCode.value = "";
    emit("notify", t("两步验证已启用"), "ok");
    await loadAudit();
  } catch (err) {
    const message = err instanceof Error ? err.message : t("未知错误");
    if (/验证码|verification code|totp/i.test(message)) {
      totpCodeError.value = message;
      await scrollToFirstError("totp-enable-form");
    } else {
      emit("notify", t("启用两步验证失败：{reason}", { reason: message }), "err");
    }
  } finally {
    totpEnabling.value = false;
  }
}

async function disableTotp() {
  const current = totpDisablePassword.value.trim();
  const code = totpDisableCode.value.trim();
  const errors: Record<string, string> = {};
  if (!current) errors.currentPassword = t("请输入当前管理密码");
  if (!code) errors.code = t("请输入两步验证码");
  else if (!/^\d{6}$/.test(code)) errors.code = t("请输入 6 位验证码");
  clearErrors(totpDisableErrors);
  Object.assign(totpDisableErrors, errors);
  if (Object.keys(errors).length > 0) {
    await scrollToFirstError("totp-disable-form");
    return;
  }
  totpDisabling.value = true;
  try {
    await api.totpDisable(current, code);
    totpEnabled.value = false;
    totpDisablePassword.value = "";
    totpDisableCode.value = "";
    emit("notify", t("两步验证已关闭"), "ok");
    await loadAudit();
  } catch (err) {
    const message = err instanceof Error ? err.message : t("未知错误");
    clearErrors(totpDisableErrors);
    if (/当前密码|current password/i.test(message)) {
      totpDisableErrors.currentPassword = message;
      await scrollToFirstError("totp-disable-form");
    } else if (/验证码|verification code|totp/i.test(message)) {
      totpDisableErrors.code = message;
      await scrollToFirstError("totp-disable-form");
    } else {
      emit("notify", t("关闭两步验证失败：{reason}", { reason: message }), "err");
    }
  } finally {
    totpDisabling.value = false;
  }
}

async function copyTotpText(text: string, label: string, key: string) {
  try {
    await copyToClipboard(text);
    markCopied(key);
    emit("notify", t("{label}已复制到剪贴板", { label }), "ok");
  } catch {
    emit("notify", t("复制失败，请手动复制"), "err");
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
    parts.push(t("{count} 个后端", { count: data.backends.length }));
    effects.push(t("后端按地址合并（文件未包含的现有后端会删除，缺失 Token 保留）"));
  }
  if (Array.isArray(data.blacklist)) {
    parts.push(t("{count} 条黑名单规则", { count: data.blacklist.length }));
    effects.push(t("黑名单按类型和内容合并（不会删除未列出的规则）"));
  }
  const hasRouting = data.routing !== undefined && data.routing !== null;
  const hasSettings = data.settings !== undefined && data.settings !== null;
  const hasAlerts = data.alerts !== undefined && data.alerts !== null;
  const overrides: string[] = [];
  if (hasRouting) {
    parts.push(t("分配与缓存设置"));
    overrides.push(t("分配与缓存设置"));
  }
  if (hasSettings) {
    parts.push(t("防护设置"));
    overrides.push(t("防护设置"));
  }
  if (hasAlerts) {
    parts.push(t("告警通知配置"));
    overrides.push(t("告警通知配置"));
  }
  if (overrides.length > 0) {
    effects.push(t("{items}会覆盖当前值", { items: overrides.join(t("、")) }));
  }
  return t("文件「{name}」包含 {parts}。导入后{effects}。是否继续？", {
    name: pendingImportName.value,
    parts: parts.join(t("、")),
    effects: effects.join(t("；")),
  });
});

function validatePasswordChange(): Record<string, string> {
  const current = currentPassword.value.trim();
  const next = newPassword.value.trim();
  const confirm = confirmPassword.value.trim();
  const errors: Record<string, string> = {};
  if (!current) errors.currentPassword = t("请输入当前管理密码");
  if (!next) errors.newPassword = t("请输入新密码");
  else if (next.length < 8) errors.newPassword = t("新密码至少需要 8 个字符");
  else if (next.length > 128) errors.newPassword = t("新密码不能超过 128 个字符");
  else if (current && next === current) errors.newPassword = t("新密码不能与当前管理密码相同");
  if (!confirm) errors.confirmPassword = t("请再次输入新密码");
  else if (next && next !== confirm) errors.confirmPassword = t("两次输入的新密码不一致");
  return errors;
}

async function changePassword() {
  if (changingPassword.value) return;
  const errors = validatePasswordChange();
  clearErrors(passwordErrors);
  Object.assign(passwordErrors, errors);
  passwordFormError.value = "";
  if (Object.keys(errors).length > 0) {
    await scrollToFirstError("password-form");
    return;
  }
  changingPassword.value = true;
  try {
    await api.changePassword(currentPassword.value, newPassword.value.trim());
    currentPassword.value = "";
    newPassword.value = "";
    confirmPassword.value = "";
    emit("notify", t("管理密码已修改，其他登录会话已失效"), "ok");
    emit("passwordChanged");
    await loadAudit();
  } catch (err) {
    const message = err instanceof Error ? err.message : t("未知错误");
    const field = /当前密码|current password/i.test(message)
      ? "currentPassword"
      : /新密码|new password/i.test(message)
        ? "newPassword"
        : null;
    if (field) {
      clearErrors(passwordErrors);
      passwordErrors[field] = message;
      await scrollToFirstError("password-form");
    } else {
      passwordFormError.value = message;
      await nextTick();
      document.getElementById("password-form")?.scrollIntoView({ block: "start", behavior: "smooth" });
    }
  } finally {
    changingPassword.value = false;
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
    emit("notify", t("配置已导出到文件"), "ok");
  } catch (err) {
    emit(
      "notify",
      t("导出失败：{reason}", {
        reason: err instanceof Error ? err.message : t("未知错误"),
      }),
      "err",
    );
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
      throw new Error(t("配置文件必须是 JSON 对象"));
    }
    const record = parsed as Record<string, unknown>;
    if (!hasImportableConfig(record)) {
      throw new Error(t("配置文件中没有可导入的配置项"));
    }
    pendingImport.value = record;
    pendingImportName.value = file.name;
  } catch (err) {
    emit(
      "notify",
      t("读取配置文件失败：{reason}", {
        reason: err instanceof Error ? err.message : t("文件格式无效"),
      }),
      "err",
    );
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
      t("配置导入成功（{count} 个后端{alerts}）", {
        count: res.importedBackends,
        alerts: res.alertsImported ? t("，告警配置已更新") : "",
      }),
      "ok",
    );
    emit("configImported");
    await loadAudit();
  } catch (err) {
    emit(
      "notify",
      t("导入失败：{reason}", {
        reason: err instanceof Error ? err.message : t("未知错误"),
      }),
      "err",
    );
  } finally {
    importing.value = false;
  }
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
    auditError.value = err instanceof Error ? err.message : t("未知错误");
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
  get "backend.create"() {
    return t("添加后端");
  },
  get "backend.update"() {
    return t("编辑后端");
  },
  get "backend.delete"() {
    return t("删除后端");
  },
  get "backend.action"() {
    return t("后端操作");
  },
  get "routing.update"() {
    return t("更新分配与缓存设置");
  },
  get "settings.update"() {
    return t("保存设置");
  },
  get "password.change"() {
    return t("修改管理密码");
  },
  get "password.change.failure"() {
    return t("修改管理密码失败");
  },
  get "cache.purge"() {
    return t("清空结果缓存");
  },
  get "converters.bind_backend"() {
    return t("关联托管后端");
  },
  get "converters.settings.save"() {
    return t("保存转换器设置");
  },
  get "converters.install"() {
    return t("安装转换器");
  },
  get "converters.uninstall"() {
    return t("卸载转换器");
  },
  get "converters.start"() {
    return t("启动转换器");
  },
  get "converters.stop"() {
    return t("停止转换器");
  },
  get "converters.restart"() {
    return t("重启转换器");
  },
  get "converters.update"() {
    return t("更新转换器");
  },
  get "converters.rollback"() {
    return t("回滚转换器");
  },
  get "config.import"() {
    return t("导入配置");
  },
  get "alert.test"() {
    return t("测试告警");
  },
  get "login.success"() {
    return t("登录成功");
  },
  get "login.failure"() {
    return t("登录失败");
  },
  get "login.blocked"() {
    return t("登录次数受限");
  },
  get "logs.clear"() {
    return t("清空请求日志");
  },
  get "logs.prune"() {
    return t("清理过期日志");
  },
  get "storage.cleanup"() {
    return t("清理存储数据");
  },
  get "security.totp.enable"() {
    return t("启用两步验证");
  },
  get "security.totp.disable"() {
    return t("关闭两步验证");
  },
  get "subscription_url_mask.update"() {
    return t("修改订阅地址脱敏开关");
  },
  get "star_device_start"() {
    return t("发起 Star 验证");
  },
  get "star_verify"() {
    return t("完成 Star 验证");
  },
  get "star_revalidate"() {
    return t("复核 Star 状态");
  },
  get "star_reset"() {
    return t("解除 Star 验证");
  },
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
  await Promise.allSettled([loadAudit(), loadTotp(), loadStarStatus()]);
  ready.value = true;
}

onMounted(() => {
  void initialize();
});
</script>

<template>
  <div class="st-page">
    <UiPageLoading v-if="!ready" :label="t('正在加载系统信息...')" />
    <template v-else>
    <div class="st-settings-grid">
      <section id="system-star" class="st-card st-settings-section lg:col-span-2">
        <header class="st-settings-section-head">
          <div class="st-settings-head-main">
            <span class="st-head-icon st-head-icon--amber"><Star class="h-3.5 w-3.5" /></span>
            <h3>{{ t("订阅地址脱敏与 GitHub Star") }}</h3>
          </div>
        </header>
        <div class="st-settings-section-body st-star-card-body">
          <div class="st-star-setting-row">
            <div class="st-star-setting-copy">
              <p class="st-star-setting-title">{{ t("订阅地址与 ID 强制脱敏") }}</p>
              <p class="st-star-setting-desc">
                {{ t("默认强制对订阅统计、概览排行、日志、短链、聚合源与黑名单中的订阅地址和订阅 ID 打码（保留域名）；关闭脱敏须先完成 GitHub Star 验证。") }}
              </p>
              <p v-if="subscriptionUrlsMasked && !maskSubscriptionUrls && !isStarVerified" class="st-star-setting-warn">
                {{ t("当前尚未完成 Star 验证，系统已自动保持强制脱敏；完成验证后才会恢复为完整明文。") }}
              </p>
            </div>
            <label class="st-star-setting-control">
              <UiSwitch
                :model-value="subscriptionUrlsMasked"
                :disabled="updatingMask"
                :label="t('订阅地址脱敏')"
                @update:model-value="onMaskToggle"
              />
              <span>{{ subscriptionUrlsMasked ? t("已开启脱敏") : t("已关闭脱敏") }}</span>
            </label>
          </div>

          <div v-if="starSession" class="st-star-account-box">
            <div class="st-star-account-identity">
              <img
                v-if="starSession.avatarUrl"
                :src="starSession.avatarUrl"
                :alt="starSession.login"
                class="st-star-avatar"
                referrerpolicy="no-referrer"
              />
              <div class="st-star-account-text">
                <div class="st-star-account-name-row">
                  <a
                    :href="`https://github.com/${starSession.login}`"
                    target="_blank"
                    rel="noopener noreferrer"
                    class="st-star-login"
                  >@{{ starSession.login }}</a>
                  <span v-if="starSession.ownerExempt" class="st-pill st-pill--ok">
                    <ShieldCheck class="h-3 w-3" /> {{ t("仓库作者自动豁免") }}
                  </span>
                  <span v-else-if="starSession.starred" class="st-pill st-pill--ok">
                    <Star class="h-3 w-3" /> {{ t("已 Star") }}
                  </span>
                  <span v-else class="st-pill st-pill--warn">
                    <CircleAlert class="h-3 w-3" /> {{ t("尚未 Star") }}
                  </span>
                </div>
                <p class="st-star-account-meta">
                  {{ t("上次核验：{time}", { time: formatTime(starSession.verifiedAt) }) }}
                  · {{ t("验证有效期至 {time}", { time: formatFullTime(starSession.expiresAt) }) }}
                </p>
              </div>
            </div>
            <div class="st-star-account-actions">
              <a
                v-if="!starSession.starred && !starSession.ownerExempt"
                :href="starRepoUrl"
                target="_blank"
                rel="noopener noreferrer"
                class="st-btn st-btn--primary st-btn--sm inline-flex items-center justify-center gap-1.5"
              >
                <Star class="h-3.5 w-3.5" />
                {{ t("去仓库点亮 Star") }}
                <ExternalLink class="h-3 w-3" />
              </a>
              <UiButton
                variant="quiet"
                size="sm"
                :loading="refreshingStar"
                :disabled="refreshingStar || resettingStar"
                @click="refreshStar"
              >
                <RefreshCw class="h-3.5 w-3.5" />
                {{ t("刷新状态") }}
              </UiButton>
              <UiButton
                variant="danger-quiet"
                size="sm"
                :loading="resettingStar"
                :disabled="refreshingStar || resettingStar"
                @click="resetStar"
              >
                <Unlink class="h-3.5 w-3.5" />
                {{ t("解除验证") }}
              </UiButton>
            </div>
          </div>

          <div v-else class="st-star-account-box st-star-account-box--empty">
            <div class="st-star-account-identity">
              <span class="st-star-empty-icon" aria-hidden="true">
                <Github class="h-4.5 w-4.5" />
              </span>
              <div class="st-star-account-text">
                <p class="st-star-setting-title">{{ t("尚未完成 GitHub Star 验证") }}</p>
                <p class="st-star-setting-desc">{{ t("零 scope 授权，仅核验公开身份与是否已点亮 Star；仓库作者自动豁免。") }}</p>
              </div>
            </div>
            <div class="st-star-account-actions">
              <UiButton variant="primary" size="sm" @click="requestOpenStarVerify()">
                <Github class="h-3.5 w-3.5" />
                {{ t("开始 GitHub 验证") }}
              </UiButton>
            </div>
          </div>

          <p class="st-hint !mt-0">
            {{ t("数据库始终通过 db.key（AES-256-GCM）加密存储完整订阅地址，统计、筛选与转换不受影响。") }}
          </p>
        </div>
      </section>

      <section id="system-config" class="st-card st-settings-section lg:col-span-2">
        <header class="st-settings-section-head">
          <div class="st-settings-head-main">
            <span class="st-head-icon st-head-icon--green"><FileJson class="h-3.5 w-3.5" /></span>
            <h3>{{ t("配置导入导出") }}</h3>
          </div>
        </header>
        <div class="st-settings-section-body space-y-4">
          <p class="st-hint !mt-0">
            {{ t("导入前会展示影响范围，请确认文件来源可信。") }}
          </p>
          <p class="st-hint !mt-0">
            {{ t("注意：导出的 JSON 不包含数据库加密密钥 db.key；备份数据库文件时请一并备份同目录的 db.key，否则日志、短链与聚合源中的加密地址将无法恢复。") }}
          </p>
          <div class="flex flex-wrap items-center gap-3">
            <label class="flex items-center gap-2.5 text-xs text-ink-2">
              <UiSwitch v-model="includeSecrets" :label="t('同时导出后端 Token 与告警配置')" />
              {{ t("同时导出后端 Token 与告警配置（敏感）") }}
            </label>
            <div class="ml-auto flex flex-wrap items-center gap-2">
              <UiButton :disabled="exporting" @click="exportConfig" variant="quiet" size="sm">
                <Download class="h-3.5 w-3.5" />
                {{ exporting ? t("导出中...") : t("导出配置") }}
              </UiButton>
              <el-upload
                :auto-upload="false"
                :show-file-list="false"
                accept="application/json,.json"
                :on-change="handleImportChange"
              >
                <UiButton :disabled="importing" variant="primary" size="sm">
                  <Upload class="h-3.5 w-3.5" />
                  {{ importing ? t("导入中...") : t("导入配置") }}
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
            <h3>{{ t("管理密码") }}</h3>
          </div>
        </header>
        <form id="password-form" class="st-settings-section-body space-y-4" @submit.prevent="changePassword">
          <el-alert
            v-if="passwordFormError"
            :title="t('修改管理密码失败：{error}', { error: passwordFormError })"
            type="error"
            :closable="false"
            show-icon
            class="st-el-alert"
          />
          <div class="grid grid-cols-1 gap-4 sm:grid-cols-3">
            <div>
              <label class="st-label st-label--required">{{ t("当前管理密码") }}</label>
              <el-input
                v-model="currentPassword"
                :aria-label="t('当前管理密码')"
                type="password"
                show-password
                autocomplete="current-password"
                class="mono"
                :class="{ 'st-field-invalid': Boolean(passwordErrors.currentPassword) }"
                :aria-invalid="Boolean(passwordErrors.currentPassword)"
                :placeholder="t('请输入当前管理密码')"
              />
              <p v-if="passwordErrors.currentPassword" class="st-field-error" role="alert">
                {{ passwordErrors.currentPassword }}
              </p>
            </div>
            <div>
              <label class="st-label st-label--required">{{ t("新密码") }}</label>
              <el-input
                v-model="newPassword"
                :aria-label="t('新密码')"
                type="password"
                show-password
                autocomplete="new-password"
                class="mono"
                :class="{ 'st-field-invalid': Boolean(passwordErrors.newPassword) }"
                :aria-invalid="Boolean(passwordErrors.newPassword)"
                :placeholder="t('至少 8 个字符')"
              />
              <p v-if="passwordErrors.newPassword" class="st-field-error" role="alert">
                {{ passwordErrors.newPassword }}
              </p>
            </div>
            <div>
              <label class="st-label st-label--required">{{ t("确认新密码") }}</label>
              <el-input
                v-model="confirmPassword"
                :aria-label="t('确认新密码')"
                type="password"
                show-password
                autocomplete="new-password"
                class="mono"
                :class="{ 'st-field-invalid': Boolean(passwordErrors.confirmPassword) }"
                :aria-invalid="Boolean(passwordErrors.confirmPassword)"
                :placeholder="t('再次输入新密码')"
              />
              <p v-if="passwordErrors.confirmPassword" class="st-field-error" role="alert">
                {{ passwordErrors.confirmPassword }}
              </p>
            </div>
          </div>
          <div class="flex flex-wrap items-center justify-between gap-3">
            <p class="st-hint !mt-0 max-w-2xl">
              {{ t("未设置 ADMIN_PASSWORD 时，默认管理密码为") }} <code class="st-code">password</code>{{ t("，请登录后立即修改；忘记密码可执行") }} <code class="st-code">subgate set-admin-password</code> {{ t("重置。") }}
            </p>
            <UiButton type="submit" :disabled="changingPassword" variant="primary" size="sm" class="shrink-0">
              {{ changingPassword ? t("修改中...") : t("修改密码") }}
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
                <h3>{{ t("两步验证（TOTP）") }}</h3>
              </div>
              <el-tag v-if="!totpLoaded" class="st-pill">{{ t("检测中") }}</el-tag>
              <el-tag v-else class="st-pill" :class="totpEnabled ? 'st-pill--ok' : ''">
                {{ totpEnabled ? t("已启用") : t("未启用") }}
              </el-tag>
            </div>
          </div>
        </header>
        <div class="st-settings-section-body space-y-4">
          <template v-if="totpEnabled">
            <p class="st-hint !mt-0">
              {{ t("登录时需同时输入管理密码与两步验证码；关闭前需再次验证两者。") }}
            </p>
            <div id="totp-disable-form" class="grid grid-cols-1 gap-4 sm:grid-cols-2">
              <div>
                <label class="st-label st-label--required">{{ t("当前管理密码") }}</label>
                <el-input
                  v-model="totpDisablePassword"
                  :aria-label="t('当前管理密码')"
                  type="password"
                  show-password
                  autocomplete="current-password"
                  class="mono"
                  :class="{ 'st-field-invalid': Boolean(totpDisableErrors.currentPassword) }"
                  :aria-invalid="Boolean(totpDisableErrors.currentPassword)"
                  :placeholder="t('请输入当前管理密码')"
                />
                <p v-if="totpDisableErrors.currentPassword" class="st-field-error" role="alert">
                  {{ totpDisableErrors.currentPassword }}
                </p>
              </div>
              <div>
                <label class="st-label st-label--required">{{ t("两步验证码") }}</label>
                <el-input
                  v-model="totpDisableCode"
                  :aria-label="t('两步验证码')"
                  inputmode="numeric"
                  maxlength="6"
                  autocomplete="one-time-code"
                  class="mono"
                  :class="{ 'st-field-invalid': Boolean(totpDisableErrors.code) }"
                  :aria-invalid="Boolean(totpDisableErrors.code)"
                  :placeholder="t('请输入 6 位验证码')"
                />
                <p v-if="totpDisableErrors.code" class="st-field-error" role="alert">
                  {{ totpDisableErrors.code }}
                </p>
              </div>
            </div>
            <div class="flex justify-end">
              <UiButton :disabled="totpDisabling" @click="disableTotp" variant="danger-quiet" size="sm">
                {{ totpDisabling ? t("处理中...") : t("关闭两步验证") }}
              </UiButton>
            </div>
          </template>
          <template v-else>
            <p class="st-hint !mt-0">
              {{ t("启用后登录需额外输入 6 位两步验证码；丢失验证器时可在服务端执行") }}
              <code class="st-code">subgate set-admin-password</code> {{ t("重置管理密码并关闭两步验证。") }}
            </p>
            <template v-if="totpSetup">
              <div class="space-y-2 rounded-field border border-line bg-soft p-3">
                <div class="flex flex-wrap items-center justify-between gap-2">
                  <span class="text-[11px] text-ink-3">{{ t("密钥（手动添加到验证器）") }}</span>
                  <UiButton
                    @click="copyTotpText(totpSetup.secret, t('密钥'), 'totp-secret')"
                    variant="ghost"
                    size="sm"
                    class="st-copy-compact"
                    :class="{ 'is-copied': isCopied('totp-secret') }"
                  >
                    <Check v-if="isCopied('totp-secret')" class="h-3.5 w-3.5" />
                    <Copy v-else class="h-3.5 w-3.5" />
                    {{ isCopied("totp-secret") ? t("已复制") : t("复制密钥") }}
                  </UiButton>
                </div>
                <div class="mono text-ink break-all">{{ totpSetup.secret }}</div>
                <div class="flex flex-wrap items-center justify-between gap-2 pt-2">
                  <span class="text-[11px] text-ink-3">otpauth URI</span>
                  <UiButton
                    @click="copyTotpText(totpSetup.otpauthUri, 'URI', 'totp-uri')"
                    variant="ghost"
                    size="sm"
                    class="st-copy-compact"
                    :class="{ 'is-copied': isCopied('totp-uri') }"
                  >
                    <Check v-if="isCopied('totp-uri')" class="h-3.5 w-3.5" />
                    <Copy v-else class="h-3.5 w-3.5" />
                    {{ isCopied("totp-uri") ? t("已复制") : t("复制 URI") }}
                  </UiButton>
                </div>
                <div class="mono text-[11px] break-all text-ink-2">{{ totpSetup.otpauthUri }}</div>
              </div>
              <div id="totp-enable-form" class="flex flex-wrap items-start gap-2">
                <div class="w-full max-w-[220px]">
                  <label class="st-label st-label--required">{{ t("两步验证码") }}</label>
                  <el-input
                    v-model="totpCode"
                    :aria-label="t('两步验证码')"
                    inputmode="numeric"
                    maxlength="6"
                    autocomplete="one-time-code"
                    class="mono"
                    :class="{ 'st-field-invalid': Boolean(totpCodeError) }"
                    :aria-invalid="Boolean(totpCodeError)"
                    :placeholder="t('请输入 6 位验证码')"
                  />
                  <p v-if="totpCodeError" class="st-field-error" role="alert">{{ totpCodeError }}</p>
                </div>
                <div class="flex items-center gap-2 pt-[21px]">
                  <UiButton :disabled="totpEnabling" @click="enableTotp" variant="primary" size="sm">
                    {{ totpEnabling ? t("启用中...") : t("确认启用") }}
                  </UiButton>
                  <UiButton :disabled="totpEnabling" @click="cancelTotpSetup" variant="quiet" size="sm">
                    {{ t("取消") }}
                  </UiButton>
                </div>
              </div>
            </template>
            <div v-else class="flex justify-end">
              <UiButton @click="startTotpSetup" variant="quiet" size="sm">{{ t("生成两步验证密钥") }}</UiButton>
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
                <h3>{{ t("操作记录") }}</h3>
              </div>
              <div class="st-settings-head-actions flex min-w-0 flex-wrap items-center justify-end gap-1.5">
                <TableColumnFilter
                  :columns="auditColumnsAll"
                  :hidden="auditHiddenColumns"
                  :is-default="auditColumnsDefault"
                  @toggle="toggleAuditColumn"
                  @reset="resetAuditColumns"
                />
                <UiButton :disabled="auditLoading" @click="loadAudit()" variant="quiet" size="sm" class="shrink-0">
                  <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': auditLoading }" />
                  {{ t("刷新") }}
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
          :label="t('操作记录')"
          :loading="auditLoading && auditItems.length === 0"
          :skeleton-rows="3"
          :empty="!auditLoading && auditItems.length === 0"
        >
          <template #cell-time="{ row: item }">{{ formatTime(item.ts) }}</template>
          <template #cell-actor="{ row: item }">{{ item.actor || "—" }}</template>
          <template #cell-action="{ row: item }">
            <el-tag class="st-pill" :class="auditTone(item.action)" :title="auditLabel(item.action)">
              {{ auditLabel(item.action) }}
            </el-tag>
          </template>
          <template #cell-target="{ row: item }">
            <span class="block truncate" :title="item.target || ''">{{ item.target || "—" }}</span>
          </template>
          <template #cell-detail="{ row: item }">
            <span class="block truncate" :title="item.detail || ''">{{ item.detail || "—" }}</span>
          </template>
          <template #cell-ip="{ row: item }">
            <div class="mono break-all text-ink-3">{{ item.ip }}</div>
            <div
              v-if="ipGeoText(item.ip)"
              class="mt-0.5 truncate text-[11px] text-ink-3"
              :title="ipGeoText(item.ip)"
            >
              {{ ipGeoText(item.ip) }}
            </div>
          </template>
          <template #mobile="{ row: item }">
            <MobileCard compact>
              <template #title>
                <el-tag class="st-pill" :class="auditTone(item.action)">{{ auditLabel(item.action) }}</el-tag>
              </template>
              <template #aside>
                <span class="mono">{{ formatTime(item.ts) }}</span>
              </template>
              <template v-if="item.detail || item.target" #subtitle>
                {{ item.detail || item.target }}
              </template>
              <p v-if="item.detail && item.target" class="mono break-all text-[11.5px] leading-relaxed text-ink-3">
                {{ item.target }}
              </p>
              <div v-if="item.ip" class="st-mcard-facts">
                <span class="st-mcard-facts__item">{{ t("来源 IP") }} <span class="mono">{{ item.ip }}</span></span>
                <span v-if="ipGeoText(item.ip)" class="st-mcard-facts__item">{{ ipGeoText(item.ip) }}</span>
              </div>
            </MobileCard>
          </template>
          <template #empty>
            <EmptyState
              :title="auditError ? t('加载操作记录失败') : t('暂无操作记录')"
              :description="auditError || undefined"
            />
          </template>
        </DataTable>
        <UiPagination
          :total="auditTotal"
          :page="auditPage"
          :page-size="auditPageSize"
          :unit="t('条记录')"
          :disabled="auditLoading"
          @update:page="onAuditPageChange"
          @update:page-size="onAuditPageSizeChange"
        />
      </section>
    </div>
    </template>

    <ConfirmDialog
      :open="pendingImport !== null"
      :title="t('导入配置')"
      :message="importMessage"
      :confirm-label="t('确认导入')"
      :loading="importing"
      tone="primary"
      @update:open="(value) => !value && (pendingImport = null)"
      @confirm="confirmImport"
    />
  </div>
</template>

<style scoped>
.st-star-card-body {
  display: flex;
  flex-direction: column;
  gap: 12px;
}

.st-star-setting-row,
.st-star-account-box {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px 16px;
  padding: 12px 14px;
  border-radius: 11px;
  border: 1px solid var(--st-line);
  background: var(--st-bg-soft);
}

.st-star-account-box--empty {
  border-style: dashed;
}

.st-star-setting-copy {
  min-width: 0;
  flex: 1 1 auto;
}

.st-star-setting-title {
  margin: 0;
  font-size: 13px;
  font-weight: 600;
  line-height: 1.4;
  color: var(--st-ink);
}

.st-star-setting-desc {
  margin: 3px 0 0;
  font-size: 12px;
  line-height: 1.5;
  color: var(--st-ink-3);
}

.st-star-setting-warn {
  margin: 4px 0 0;
  font-size: 12px;
  line-height: 1.5;
  color: var(--st-warn);
}

.st-star-setting-control {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  flex: none;
  font-size: 12.5px;
  color: var(--st-ink-2);
  white-space: nowrap;
  cursor: pointer;
}

.st-star-account-identity {
  display: flex;
  align-items: center;
  gap: 12px;
  min-width: 0;
  flex: 1 1 auto;
}

.st-star-avatar {
  width: 38px;
  height: 38px;
  border-radius: 999px;
  border: 1px solid var(--st-line);
  object-fit: cover;
  flex: none;
}

.st-star-empty-icon {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 36px;
  height: 36px;
  border-radius: 10px;
  flex: none;
  color: var(--st-ink-3);
  background: color-mix(in srgb, var(--st-ink) 6%, transparent);
}

.st-star-account-text {
  min-width: 0;
  flex: 1 1 auto;
}

.st-star-account-name-row {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 6px 8px;
}

.st-star-login {
  font-size: 13.5px;
  font-weight: 600;
  color: var(--st-ink);
  text-decoration: none;
  word-break: break-all;
}

.st-star-login:hover {
  text-decoration: underline;
}

.st-star-account-meta {
  margin: 3px 0 0;
  font-size: 12px;
  line-height: 1.45;
  color: var(--st-ink-3);
}

.st-star-account-actions {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 8px;
  flex: none;
}

@media (max-width: 639px) {
  .st-star-setting-row,
  .st-star-account-box {
    flex-direction: column;
    align-items: stretch;
    gap: 10px;
    padding: 12px;
  }

  .st-star-setting-control {
    justify-content: space-between;
    width: 100%;
    padding-top: 8px;
    border-top: 1px solid var(--st-line);
    min-height: 36px;
  }

  .st-star-account-actions {
    width: 100%;
  }

  .st-star-account-actions :deep(.st-btn),
  .st-star-account-actions > a.st-btn {
    flex: 1 1 auto;
    min-height: 36px;
    justify-content: center;
  }
}
</style>
