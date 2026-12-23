import { t } from "@shared/i18n";
import type { AlertSettingsInput, AlertSettingsView } from "@shared/types";
import { computed, nextTick, reactive, ref, watch } from "vue";
import { api } from "../api";

export type AlertField = keyof AlertSettingsInput;
export type AlertFieldErrors = Partial<Record<AlertField, string>>;
export type AlertNotify = (msg: string, tone?: "ok" | "err") => void;

export const ALERT_FORM_ID = "notifications-form";
export const ALERT_WEBHOOK_URL_MAX = 2048;
export const ALERT_COOLDOWN_MIN = 10;
export const ALERT_COOLDOWN_MAX = 86400;

function defaultForm(): AlertSettingsInput {
  return { webhookUrl: "", cooldownSec: 300 };
}

export function validateAlertForm(form: AlertSettingsInput): AlertFieldErrors {
  const errors: AlertFieldErrors = {};
  const url = form.webhookUrl.trim();
  if (url.length > ALERT_WEBHOOK_URL_MAX) {
    errors.webhookUrl = t("Webhook 地址不能超过 {max} 个字符", { max: ALERT_WEBHOOK_URL_MAX });
  } else if (url) {
    let valid = false;
    try {
      const parsed = new URL(url);
      valid =
        (parsed.protocol === "http:" || parsed.protocol === "https:") &&
        Boolean(parsed.hostname);
    } catch {
      valid = false;
    }
    if (!valid) errors.webhookUrl = t("Webhook 地址必须是有效的 http:// 或 https:// 地址");
  }
  const cooldown = Number(form.cooldownSec);
  if (
    !Number.isInteger(cooldown) ||
    cooldown < ALERT_COOLDOWN_MIN ||
    cooldown > ALERT_COOLDOWN_MAX
  ) {
    errors.cooldownSec = t("同类告警冷却需为 {min}–{max} 秒", {
      min: ALERT_COOLDOWN_MIN,
      max: ALERT_COOLDOWN_MAX,
    });
  }
  return errors;
}

function errorMessage(err: unknown): string {
  return err instanceof Error ? err.message : t("未知错误");
}

/**
 * 通知设置的数据流：加载、编辑态、校验、保存与测试发送。
 * 页面只负责渲染；后续增加通知字段或能力时在这里扩展。
 */
export function useAlertSettings(notify: AlertNotify) {
  const loading = ref(true);
  const loadError = ref("");
  const settings = ref<AlertSettingsView | null>(null);
  const editing = ref(false);
  const saving = ref(false);
  const testing = ref(false);
  const form = reactive<AlertSettingsInput>(defaultForm());
  const formErrors = reactive<AlertFieldErrors>({});
  const saveError = ref("");

  const configured = computed(() => Boolean(settings.value?.configured));

  function clearFormErrors() {
    for (const key of Object.keys(formErrors) as AlertField[]) delete formErrors[key];
  }

  function clearFieldError(key: AlertField) {
    delete formErrors[key];
    saveError.value = "";
  }

  watch(
    () => form.webhookUrl,
    () => clearFieldError("webhookUrl"),
  );
  watch(
    () => form.cooldownSec,
    () => clearFieldError("cooldownSec"),
  );

  function applySettings(view: AlertSettingsView) {
    form.webhookUrl = view.webhookUrl;
    form.cooldownSec = view.cooldownSec || defaultForm().cooldownSec;
  }

  async function focusFormError() {
    await nextTick();
    const formEl = document.getElementById(ALERT_FORM_ID);
    const target = formEl?.querySelector<HTMLElement>(".st-field-invalid, .st-field-error");
    if (!target) return;
    target.scrollIntoView({ block: "center", behavior: "smooth" });
    const focusable = target.matches("input, textarea, button")
      ? target
      : target.querySelector<HTMLElement>("input:not([type='hidden']), textarea, button");
    focusable?.focus({ preventScroll: true });
  }

  async function load() {
    loading.value = true;
    loadError.value = "";
    try {
      const view = await api.alertSettings();
      settings.value = view;
      applySettings(view);
    } catch (err) {
      loadError.value = errorMessage(err);
    } finally {
      loading.value = false;
    }
  }

  function startEdit() {
    clearFormErrors();
    saveError.value = "";
    if (settings.value) applySettings(settings.value);
    editing.value = true;
  }

  function cancelEdit() {
    if (saving.value) return;
    clearFormErrors();
    saveError.value = "";
    if (settings.value) applySettings(settings.value);
    editing.value = false;
  }

  async function save() {
    if (saving.value) return;
    const errors = validateAlertForm(form);
    clearFormErrors();
    Object.assign(formErrors, errors);
    saveError.value = "";
    if (Object.keys(errors).length > 0) {
      await focusFormError();
      return;
    }
    saving.value = true;
    try {
      const view = await api.saveAlertSettings({
        webhookUrl: form.webhookUrl.trim(),
        cooldownSec: Number(form.cooldownSec),
      });
      settings.value = view;
      applySettings(view);
      editing.value = false;
      notify(view.configured ? t("Webhook 通知已启用") : t("已关闭 Webhook 通知"), "ok");
    } catch (err) {
      const message = errorMessage(err);
      const field: AlertField | null = /webhook|地址/i.test(message)
        ? "webhookUrl"
        : /cooldown|冷却/i.test(message)
          ? "cooldownSec"
          : null;
      if (field) {
        clearFormErrors();
        formErrors[field] = message;
        await focusFormError();
      } else {
        saveError.value = message;
        await nextTick();
        document
          .getElementById(ALERT_FORM_ID)
          ?.scrollIntoView({ block: "start", behavior: "smooth" });
      }
    } finally {
      saving.value = false;
    }
  }

  async function sendTest() {
    if (testing.value) return;
    testing.value = true;
    try {
      const res = await api.testAlert();
      notify(
        res.ok
          ? t("测试告警已发送（状态码 {status}）", { status: res.status ?? 200 })
          : t("测试告警失败：{reason}", { reason: res.error ?? t("未知错误") }),
        res.ok ? "ok" : "err",
      );
    } catch (err) {
      notify(t("测试告警失败：{reason}", { reason: errorMessage(err) }), "err");
    } finally {
      testing.value = false;
    }
  }

  return {
    loading,
    loadError,
    settings,
    configured,
    editing,
    saving,
    testing,
    form,
    formErrors,
    saveError,
    load,
    startEdit,
    cancelEdit,
    save,
    sendTest,
  };
}
