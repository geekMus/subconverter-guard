<script setup lang="ts">
import type { AlertSettingsInput, AlertSettingsView } from "@shared/types";
import { Bell, CheckCircle2, RefreshCw, Save, Settings2, ShieldAlert } from "lucide-vue-next";
import { computed, nextTick, onMounted, reactive, ref, watch } from "vue";
import { api } from "../api";
import UiButton from "./ui/UiButton.vue";
import UiPageLoading from "./ui/UiPageLoading.vue";
import UiSelect from "./ui/UiSelect.vue";

const emit = defineEmits<{
  notify: [msg: string, tone?: "ok" | "err"];
}>();

const loading = ref(true);
const loadError = ref("");
const alertSettings = ref<AlertSettingsView | null>(null);
const editing = ref(false);
const saving = ref(false);
const testing = ref(false);
const alertForm = reactive<AlertSettingsInput>({
  webhookUrl: "",
  webhookType: "generic",
  telegramChatId: "",
  cooldownSec: 300,
});
const formErrors = reactive<Record<string, string>>({});
const saveError = ref("");
const ALERT_FORM_FIELDS = ["webhookUrl", "webhookType", "telegramChatId", "cooldownSec"] as const;

function clearFormErrors() {
  for (const key of Object.keys(formErrors)) delete formErrors[key];
}

for (const key of ALERT_FORM_FIELDS) {
  watch(
    () => alertForm[key],
    () => {
      delete formErrors[key];
      if (key === "webhookType") delete formErrors.telegramChatId;
      saveError.value = "";
    },
  );
}

async function focusFormError() {
  await nextTick();
  const form = document.getElementById("notifications-form");
  const target = form?.querySelector<HTMLElement>(".st-field-invalid, .st-field-error");
  if (!target) return;
  target.scrollIntoView({ block: "center", behavior: "smooth" });
  const focusable = target.matches("input, textarea, button")
    ? target
    : target.querySelector<HTMLElement>("input:not([type='hidden']), textarea, button");
  focusable?.focus({ preventScroll: true });
}

function validateAlertForm(): Record<string, string> {
  const errors: Record<string, string> = {};
  const url = alertForm.webhookUrl.trim();
  if (url.length > 2048) {
    errors.webhookUrl = "Webhook 地址不能超过 2048 个字符";
  } else if (url) {
    let valid = false;
    try {
      const parsed = new URL(url);
      valid = (parsed.protocol === "http:" || parsed.protocol === "https:") && Boolean(parsed.hostname);
    } catch {
      valid = false;
    }
    if (!valid) errors.webhookUrl = "Webhook 地址必须是有效的 http:// 或 https:// 地址";
  }
  if (alertForm.webhookType === "telegram" && url && !alertForm.telegramChatId.trim()) {
    errors.telegramChatId = "Telegram 告警需要填写 Chat ID";
  }
  const cooldown = Number(alertForm.cooldownSec);
  if (!Number.isInteger(cooldown) || cooldown < 10 || cooldown > 86400) {
    errors.cooldownSec = "同类告警冷却需为 10–86400 秒";
  }
  return errors;
}

const ALERT_TYPE_OPTIONS = [
  { value: "generic", label: "通用 Webhook" },
  { value: "feishu", label: "飞书" },
  { value: "wecom", label: "企业微信" },
  { value: "telegram", label: "Telegram" },
];

const CHANNELS = [
  { type: "generic", label: "通用 Webhook", desc: "向指定地址 POST JSON 负载，适合自建通知服务" },
  { type: "feishu", label: "飞书", desc: "飞书群机器人自定义 Webhook" },
  { type: "wecom", label: "企业微信", desc: "企业微信群机器人 Webhook" },
  { type: "telegram", label: "Telegram", desc: "Telegram Bot API，需同时填写 Chat ID" },
];

const EVENTS = [
  {
    title: "后端",
    items: [
      "后端因连续失败被自动暂停",
      "后端连接检测失败或恢复",
      "后端恢复接收请求",
      "全部后端不可用",
      "订阅节点发生变化（新增 / 移除 / 变更）",
    ],
  },
  {
    title: "订阅提醒",
    items: [
      "订阅即将到期（7 天内）",
      "订阅已过期",
      "订阅流量达到 80%",
      "订阅流量用尽",
    ],
  },
];

const configured = computed(() => Boolean(alertSettings.value?.configured));
const typeLabel = computed(
  () =>
    ALERT_TYPE_OPTIONS.find((item) => item.value === alertSettings.value?.webhookType)?.label ??
    alertSettings.value?.webhookType ??
    "—",
);

function applyAlertSettings(view: AlertSettingsView) {
  alertForm.webhookUrl = view.webhookUrl;
  alertForm.webhookType = view.webhookType || "generic";
  alertForm.telegramChatId = view.telegramChatId || "";
  alertForm.cooldownSec = view.cooldownSec || 300;
}

async function loadAlertSettings() {
  loading.value = true;
  loadError.value = "";
  try {
    const view = await api.alertSettings();
    alertSettings.value = view;
    applyAlertSettings(view);
  } catch (err) {
    loadError.value = err instanceof Error ? err.message : "未知错误";
  } finally {
    loading.value = false;
  }
}

function editAlertSettings() {
  clearFormErrors();
  saveError.value = "";
  if (alertSettings.value) applyAlertSettings(alertSettings.value);
  editing.value = true;
}

function cancelAlertEdit() {
  if (saving.value) return;
  clearFormErrors();
  saveError.value = "";
  if (alertSettings.value) applyAlertSettings(alertSettings.value);
  editing.value = false;
}

async function saveAlertSettings() {
  if (saving.value) return;
  const errors = validateAlertForm();
  clearFormErrors();
  Object.assign(formErrors, errors);
  saveError.value = "";
  if (Object.keys(errors).length > 0) {
    await focusFormError();
    return;
  }
  saving.value = true;
  try {
    const res = await api.saveAlertSettings({
      ...alertForm,
      webhookUrl: alertForm.webhookUrl.trim(),
      telegramChatId: alertForm.telegramChatId.trim(),
      cooldownSec: Number(alertForm.cooldownSec),
    });
    alertSettings.value = res;
    applyAlertSettings(res);
    editing.value = false;
    emit("notify", res.configured ? "告警配置已保存并生效" : "已关闭告警通知", "ok");
  } catch (err) {
    const message = err instanceof Error ? err.message : "未知错误";
    const field = /Webhook 地址/.test(message)
      ? "webhookUrl"
      : /Chat ID/.test(message)
        ? "telegramChatId"
        : /告警类型/.test(message)
          ? "webhookType"
          : /冷却/.test(message)
            ? "cooldownSec"
            : null;
    if (field) {
      clearFormErrors();
      formErrors[field] = message;
      await focusFormError();
    } else {
      saveError.value = message;
      await nextTick();
      document.getElementById("notifications-form")?.scrollIntoView({ block: "start", behavior: "smooth" });
    }
  } finally {
    saving.value = false;
  }
}

async function sendTestAlert() {
  if (testing.value) return;
  testing.value = true;
  try {
    const res = await api.testAlert();
    emit(
      "notify",
      res.ok
        ? `测试告警已发送（状态码 ${res.status ?? 200}）`
        : `测试告警失败：${res.error ?? "未知错误"}`,
      res.ok ? "ok" : "err",
    );
  } catch (err) {
    emit("notify", `测试告警失败：${err instanceof Error ? err.message : "未知错误"}`, "err");
  } finally {
    testing.value = false;
  }
}

onMounted(() => {
  void loadAlertSettings();
});
</script>

<template>
  <div class="st-page">
    <UiPageLoading v-if="loading" label="正在加载通知设置..." />
    <div
      v-else-if="loadError && !alertSettings"
      class="st-card flex flex-col items-center gap-3 px-5 py-14 text-center"
    >
      <p class="text-sm font-medium text-danger">加载通知设置失败：{{ loadError }}</p>
      <UiButton @click="loadAlertSettings" variant="quiet" size="sm">
        <RefreshCw class="h-3.5 w-3.5" />
        重新加载
      </UiButton>
    </div>

    <div v-else class="st-settings-grid">
      <section id="notifications-config" class="st-card st-settings-section lg:col-span-2">
        <header class="st-settings-section-head">
          <div class="st-settings-head-main">
            <span class="st-head-icon st-head-icon--amber"><Bell class="h-3.5 w-3.5" /></span>
            <h3>告警通知</h3>
          </div>
          <el-tag
            v-if="alertSettings"
            class="st-pill"
            :class="configured ? 'st-pill--ok' : 'st-pill--warn'"
          >
            {{ configured ? "已启用" : "未配置" }}
          </el-tag>
        </header>
        <div class="st-settings-section-body space-y-4">
          <template v-if="!editing">
            <div v-if="configured" class="grid grid-cols-1 gap-3 md:grid-cols-3">
              <div class="rounded-field border border-line bg-soft px-3.5 py-3 md:col-span-3">
                <p class="st-label !mb-0">Webhook 地址</p>
                <code class="mono mt-1 block break-all text-[12px] text-ink">{{ alertSettings?.webhookUrl }}</code>
              </div>
              <div class="rounded-field border border-line bg-soft px-3.5 py-3">
                <p class="st-label !mb-0">通知渠道</p>
                <p class="mt-1 text-[12px] text-ink">{{ typeLabel }}</p>
              </div>
              <div class="rounded-field border border-line bg-soft px-3.5 py-3">
                <p class="st-label !mb-0">同类告警冷却</p>
                <p class="mt-1 text-[12px] text-ink">{{ alertSettings?.cooldownSec }} 秒</p>
              </div>
              <div class="rounded-field border border-line bg-soft px-3.5 py-3">
                <p class="st-label !mb-0">Telegram Chat ID</p>
                <p class="mt-1 text-[12px] text-ink">
                  {{
                    alertSettings?.webhookType === "telegram"
                      ? alertSettings?.telegramChatId
                        ? "已配置"
                        : "未配置"
                      : "不适用"
                  }}
                </p>
              </div>
            </div>
            <div v-else class="rounded-field border border-line bg-soft px-3.5 py-3">
              <p class="text-xs leading-relaxed text-ink-2">
                还没有配置告警通知。点击「编辑配置」填写 Webhook 地址并保存；留空保存会关闭告警。
              </p>
              <p class="st-hint !mb-0">
                环境变量 <code class="st-code">ALERT_WEBHOOK_URL</code>、<code class="st-code">ALERT_WEBHOOK_TYPE</code> 只作为初始默认值，后台保存后会以这里的配置为准。
              </p>
            </div>
            <div class="flex flex-wrap items-center justify-end gap-2">
              <div class="flex flex-wrap gap-2">
                <UiButton @click="editAlertSettings" variant="quiet" size="sm">
                  <Settings2 class="h-3.5 w-3.5" />
                  编辑配置
                </UiButton>
                <UiButton
                  :disabled="testing || !configured"
                  @click="sendTestAlert"
                  variant="quiet"
                  size="sm"
                >
                  <Bell class="h-3.5 w-3.5" />
                  {{ testing ? "发送中..." : "发送测试告警" }}
                </UiButton>
              </div>
            </div>
          </template>

          <form v-else id="notifications-form" class="space-y-4" @submit.prevent="saveAlertSettings">
            <el-alert
              v-if="saveError"
              :title="`保存告警配置失败：${saveError}`"
              type="error"
              :closable="false"
              show-icon
              class="st-el-alert"
            />
            <div>
              <label class="st-label">Webhook 地址</label>
              <el-input
                v-model="alertForm.webhookUrl"
                aria-label="Webhook 地址"
                placeholder="https://example.com/webhook"
                class="mono"
                :class="{ 'st-field-invalid': Boolean(formErrors.webhookUrl) }"
                :aria-invalid="Boolean(formErrors.webhookUrl)"
              />
              <p v-if="formErrors.webhookUrl" class="st-field-error" role="alert">{{ formErrors.webhookUrl }}</p>
              <p v-else class="st-hint">支持通用 Webhook、飞书、企业微信和 Telegram；留空保存会关闭告警。</p>
            </div>
            <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
              <div>
                <label class="st-label st-label--required">告警类型</label>
                <UiSelect
                  v-model="alertForm.webhookType"
                  :options="ALERT_TYPE_OPTIONS"
                  aria-label="告警类型"
                  :class="{ 'st-field-invalid': Boolean(formErrors.webhookType) }"
                  :aria-invalid="Boolean(formErrors.webhookType)"
                />
                <p v-if="formErrors.webhookType" class="st-field-error" role="alert">{{ formErrors.webhookType }}</p>
              </div>
              <div>
                <label class="st-label st-label--required">同类告警冷却（秒）</label>
                <el-input-number
                  v-model="alertForm.cooldownSec"
                  aria-label="同类告警冷却（秒）"
                  :min="10"
                  :max="86400"
                  class="st-el-number mono"
                  :class="{ 'st-field-invalid': Boolean(formErrors.cooldownSec) }"
                  :aria-invalid="Boolean(formErrors.cooldownSec)"
                />
                <p v-if="formErrors.cooldownSec" class="st-field-error" role="alert">{{ formErrors.cooldownSec }}</p>
                <p v-else class="st-hint">同一类告警在冷却时间内不会重复发送</p>
              </div>
            </div>
            <div v-if="alertForm.webhookType === 'telegram'">
              <label class="st-label" :class="{ 'st-label--required': Boolean(alertForm.webhookUrl.trim()) }">Telegram Chat ID</label>
              <el-input
                v-model="alertForm.telegramChatId"
                aria-label="Telegram Chat ID"
                placeholder="例如 123456789"
                class="mono"
                :class="{ 'st-field-invalid': Boolean(formErrors.telegramChatId) }"
                :aria-invalid="Boolean(formErrors.telegramChatId)"
              />
              <p v-if="formErrors.telegramChatId" class="st-field-error" role="alert">{{ formErrors.telegramChatId }}</p>
              <p v-else class="st-hint">
                Webhook 地址形如 <code class="st-code">https://api.telegram.org/bot&lt;token&gt;/sendMessage</code>
              </p>
            </div>
            <div class="flex flex-wrap justify-end gap-2 border-t border-line pt-4">
              <UiButton type="button" :disabled="saving" variant="quiet" size="sm" @click="cancelAlertEdit">
                取消
              </UiButton>
              <UiButton type="submit" :loading="saving" variant="primary" size="sm">
                <Save v-if="!saving" class="h-3.5 w-3.5" />
                {{ saving ? "保存中..." : "保存并生效" }}
              </UiButton>
            </div>
          </form>
        </div>
      </section>

      <section id="notifications-events" class="st-card st-settings-section">
        <header class="st-settings-section-head">
          <div class="st-settings-head-main">
            <span class="st-head-icon st-head-icon--blue"><ShieldAlert class="h-3.5 w-3.5" /></span>
            <h3>触发事件</h3>
          </div>
        </header>
        <div class="st-settings-section-body space-y-4">
          <div v-for="group in EVENTS" :key="group.title">
            <p class="st-settings-block-title">{{ group.title }}</p>
            <ul class="mt-2 space-y-2">
              <li
                v-for="item in group.items"
                :key="item"
                class="flex items-start gap-2 text-[11.5px] leading-relaxed text-ink-2"
              >
                <span class="mt-1.5 h-1.5 w-1.5 shrink-0 rounded-full bg-brand-text" aria-hidden="true" />
                <span>{{ item }}</span>
              </li>
            </ul>
          </div>
          <p class="st-hint !mb-0 border-t border-line pt-3">
            订阅类告警会按订阅标识和状态去重，消息里的订阅信息会脱敏，不会发送完整订阅 Token。
          </p>
        </div>
      </section>

      <section id="notifications-channels" class="st-card st-settings-section">
        <header class="st-settings-section-head">
          <div class="st-settings-head-main">
            <span class="st-head-icon st-head-icon--teal"><CheckCircle2 class="h-3.5 w-3.5" /></span>
            <h3>通知渠道</h3>
          </div>
        </header>
        <div class="st-settings-section-body space-y-3">
          <div
            v-for="channel in CHANNELS"
            :key="channel.type"
            class="flex items-start justify-between gap-3 rounded-field border border-line bg-soft px-3 py-2.5"
          >
            <div class="min-w-0">
              <p class="text-[12px] font-medium text-ink">{{ channel.label }}</p>
              <p class="mt-0.5 text-[11px] leading-relaxed text-ink-3">{{ channel.desc }}</p>
            </div>
            <code class="st-code shrink-0">{{ channel.type }}</code>
          </div>
          <p class="st-hint !mb-0">
            告警配置会随「系统 → 配置导入导出」的敏感项一起导出和导入。
          </p>
        </div>
      </section>
    </div>
  </div>
</template>
