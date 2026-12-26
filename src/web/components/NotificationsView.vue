<script setup lang="ts">
import { t } from "@shared/i18n";
import { Bell, Eye, EyeOff, RefreshCw, Save, Settings2, ShieldAlert } from "lucide-vue-next";
import { computed, onMounted, ref } from "vue";
import { alertEventGroups } from "../alertEvents";
import {
  ALERT_COOLDOWN_MAX,
  ALERT_COOLDOWN_MIN,
  useAlertSettings,
} from "../composables/useAlertSettings";
import UiButton from "./ui/UiButton.vue";
import UiPageLoading from "./ui/UiPageLoading.vue";

const emit = defineEmits<{
  notify: [msg: string, tone?: "ok" | "err"];
}>();

const {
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
} = useAlertSettings((msg, tone) => emit("notify", msg, tone));

const webhookRevealed = ref(false);

const maskedWebhookUrl = computed(() => {
  const raw = (settings.value?.webhookUrl ?? "").trim();
  if (!raw) return "";
  try {
    const parsed = new URL(raw);
    return `${parsed.origin}/•••`;
  } catch {
    return "•••";
  }
});

onMounted(() => {
  void load();
});
</script>

<template>
  <div class="st-page st-settings-page">
    <UiPageLoading v-if="loading" :label="t('正在加载通知设置...')" />
    <div
      v-else-if="loadError && !settings"
      class="st-card flex flex-col items-center gap-3 px-5 py-14 text-center"
    >
      <p class="text-sm font-medium text-danger">{{ t("加载通知设置失败：{error}", { error: loadError }) }}</p>
      <UiButton variant="quiet" size="sm" @click="load">
        <RefreshCw class="h-3.5 w-3.5" />
        {{ t("重新加载") }}
      </UiButton>
    </div>

    <div v-else class="st-settings-grid">
      <section id="notifications-config" class="st-card st-settings-section lg:col-span-2">
        <header class="st-settings-section-head">
          <div class="st-settings-head-main">
            <span class="st-head-icon st-head-icon--amber"><Bell class="h-3.5 w-3.5" /></span>
            <h3>{{ t("Webhook 通知") }}</h3>
          </div>
          <el-tag
            v-if="settings"
            class="st-pill"
            :class="configured ? 'st-pill--ok' : 'st-pill--warn'"
          >
            {{ configured ? t("已启用") : t("未配置") }}
          </el-tag>
        </header>
        <div class="st-settings-section-body space-y-4">
          <template v-if="!editing">
            <dl
              v-if="configured"
              class="grid grid-cols-1 gap-3 sm:grid-cols-[minmax(0,1fr)_180px]"
            >
              <div class="min-w-0">
                <dt class="st-label">{{ t("Webhook 地址") }}</dt>
                <dd class="m-0 flex flex-wrap items-center gap-2 text-[12px] leading-relaxed text-ink">
                  <span class="mono break-all">
                    {{ webhookRevealed ? settings?.webhookUrl : maskedWebhookUrl }}
                  </span>
                  <UiButton
                    variant="ghost"
                    size="sm"
                    :title="webhookRevealed ? t('隐藏') : t('显示')"
                    :aria-label="webhookRevealed ? t('隐藏 Webhook 地址') : t('显示 Webhook 地址')"
                    @click="webhookRevealed = !webhookRevealed"
                  >
                    <EyeOff v-if="webhookRevealed" class="h-3.5 w-3.5" />
                    <Eye v-else class="h-3.5 w-3.5" />
                  </UiButton>
                </dd>
              </div>
              <div>
                <dt class="st-label">{{ t("同类告警冷却") }}</dt>
                <dd class="m-0 text-[12px] leading-relaxed text-ink">{{ t("{count} 秒", { count: settings?.cooldownSec ?? 0 }) }}</dd>
              </div>
            </dl>
            <p v-else class="text-xs leading-relaxed text-ink-2">{{ t("尚未配置 Webhook，告警不会发送。") }}</p>
            <div class="flex flex-wrap items-center justify-end gap-2">
              <UiButton variant="quiet" size="sm" @click="startEdit">
                <Settings2 class="h-3.5 w-3.5" />
                {{ t("编辑配置") }}
              </UiButton>
              <UiButton
                variant="quiet"
                size="sm"
                :disabled="testing || !configured"
                @click="sendTest"
              >
                <Bell class="h-3.5 w-3.5" />
                {{ testing ? t("发送中...") : t("发送测试告警") }}
              </UiButton>
            </div>
          </template>

          <form v-else id="notifications-form" class="space-y-4" @submit.prevent="save">
            <el-alert
              v-if="saveError"
              :title="t('保存告警配置失败：{error}', { error: saveError })"
              type="error"
              :closable="false"
              show-icon
              class="st-el-alert"
            />
            <div>
              <label class="st-label">{{ t("Webhook 地址") }}</label>
              <el-input
                v-model="form.webhookUrl"
                :aria-label="t('Webhook 地址')"
                placeholder="https://example.com/webhook"
                class="mono"
                :class="{ 'st-field-invalid': Boolean(formErrors.webhookUrl) }"
                :aria-invalid="Boolean(formErrors.webhookUrl)"
              />
              <p v-if="formErrors.webhookUrl" class="st-field-error" role="alert">
                {{ formErrors.webhookUrl }}
              </p>
              <p v-else class="st-hint">{{ t("留空保存即关闭通知") }}</p>
            </div>
            <div class="sm:max-w-[220px]">
              <label class="st-label st-label--required">{{ t("同类告警冷却（秒）") }}</label>
              <el-input-number
                v-model="form.cooldownSec"
                :aria-label="t('同类告警冷却（秒）')"
                :min="ALERT_COOLDOWN_MIN"
                :max="ALERT_COOLDOWN_MAX"
                class="st-el-number mono"
                :class="{ 'st-field-invalid': Boolean(formErrors.cooldownSec) }"
                :aria-invalid="Boolean(formErrors.cooldownSec)"
              />
              <p v-if="formErrors.cooldownSec" class="st-field-error" role="alert">
                {{ formErrors.cooldownSec }}
              </p>
            </div>
            <div class="flex flex-wrap justify-end gap-2 border-t border-line pt-4">
              <UiButton
                type="button"
                variant="quiet"
                size="sm"
                :disabled="saving"
                @click="cancelEdit"
              >
                {{ t("取消") }}
              </UiButton>
              <UiButton type="submit" variant="primary" size="sm" :loading="saving">
                <Save v-if="!saving" class="h-3.5 w-3.5" />
                {{ saving ? t("保存中...") : t("保存并生效") }}
              </UiButton>
            </div>
          </form>
        </div>
      </section>

      <section id="notifications-events" class="st-card st-settings-section lg:col-span-2">
        <header class="st-settings-section-head">
          <div class="st-settings-head-main">
            <span class="st-head-icon st-head-icon--blue">
              <ShieldAlert class="h-3.5 w-3.5" />
            </span>
            <h3>{{ t("触发事件") }}</h3>
          </div>
        </header>
        <div class="st-settings-section-body space-y-3">
          <div
            v-for="group in alertEventGroups()"
            :key="group.title"
            class="flex flex-wrap items-center gap-x-2 gap-y-1.5"
          >
            <span class="st-label !mb-0 w-8 shrink-0">{{ group.title }}</span>
            <div class="flex flex-wrap gap-1.5">
              <span
                v-for="item in group.items"
                :key="item"
                class="rounded-full border border-line bg-soft px-2.5 py-1 text-[11px] leading-none text-ink-2"
              >
                {{ item }}
              </span>
            </div>
          </div>
          <p class="st-hint !mb-0 border-t border-line pt-3">
            {{ t("同类事件按冷却时间去重。") }}
          </p>
        </div>
      </section>
    </div>
  </div>
</template>
