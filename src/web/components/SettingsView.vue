<script setup lang="ts">
import { localeTag, t } from "@shared/i18n";
import type { LogStorageStats, RuntimeSettings } from "@shared/types";
import { Database, Layers, MapPin, RefreshCw, Zap } from "lucide-vue-next";
import { computed, nextTick, onBeforeUnmount, onMounted, reactive, ref, watch } from "vue";
import { api } from "../api";
import { useDraft } from "../composables/useDraft";
import { formatBytes, formatInterval, formatTime } from "../format";
import { DEFAULT_SETTINGS } from "../settingsDefaults";
import DraftSaveBar from "./ui/DraftSaveBar.vue";
import UiButton from "./ui/UiButton.vue";
import UiPageLoading from "./ui/UiPageLoading.vue";
import UiSelect from "./ui/UiSelect.vue";
import UiSwitch from "./ui/UiSwitch.vue";

const emit = defineEmits<{
  notify: [msg: string, tone?: "ok" | "err"];
  dirtyChange: [dirty: boolean, count: number];
  openConverters: [];
}>();

const GEO_MODE_OPTIONS = computed(() => [
  { value: "online", label: t("在线查询（默认）") },
  { value: "auto", label: t("本地优先，在线回退") },
  { value: "local", label: t("仅本地数据库") },
  { value: "off", label: t("关闭（仅显示缓存）") },
]);

const {
  draft: form,
  dirty: settingsDirty,
  dirtyCount,
  commit: commitSettings,
  reset: resetSettings,
} = useDraft<RuntimeSettings>(DEFAULT_SETTINGS);

const loadingSettings = ref(true);
const loaded = ref(false);
const loadError = ref("");
const saving = ref(false);
const fieldErrors = reactive<Record<string, string>>({});
const saveError = ref("");

const VALIDATED_FIELDS = [
  "rateLimitWindowSec",
  "rateLimitMax",
  "autoBanThreshold",
  "autoBanDurationMin",
  "subIdRateLimitWindowSec",
  "subIdRateLimitMax",
  "trustedProxies",
  "geoMode",
  "geoLocalDbPath",
  "snapshotRetentionDays",
  "snapshotMaxCount",
  "snapshotMaxTotalMb",
  "logRetentionDays",
  "logMaxRows",
] as const;

function clearFieldErrors() {
  for (const key of Object.keys(fieldErrors)) delete fieldErrors[key];
}

for (const key of VALIDATED_FIELDS) {
  watch(
    () => form[key],
    () => {
      delete fieldErrors[key];
      if (key === "geoMode") delete fieldErrors.geoLocalDbPath;
      saveError.value = "";
    },
  );
}
watch(
  () => [
    form.trustProxy,
    form.rateLimitEnabled,
    form.autoBanEnabled,
    form.subIdRateLimitEnabled,
    form.snapshotEnabled,
    form.geoMode,
  ],
  () => {
    if (!form.trustProxy) delete fieldErrors.trustedProxies;
    if (!form.rateLimitEnabled) {
      delete fieldErrors.rateLimitWindowSec;
      delete fieldErrors.rateLimitMax;
    }
    if (!form.rateLimitEnabled || !form.autoBanEnabled) {
      delete fieldErrors.autoBanThreshold;
      delete fieldErrors.autoBanDurationMin;
    }
    if (!form.subIdRateLimitEnabled) {
      delete fieldErrors.subIdRateLimitWindowSec;
      delete fieldErrors.subIdRateLimitMax;
    }
    if (!form.snapshotEnabled) {
      delete fieldErrors.snapshotRetentionDays;
      delete fieldErrors.snapshotMaxCount;
      delete fieldErrors.snapshotMaxTotalMb;
    }
    if (form.geoMode !== "local") delete fieldErrors.geoLocalDbPath;
    saveError.value = "";
  },
);

async function focusFirstError() {
  await nextTick();
  const formEl = document.getElementById("settings-form");
  const target = formEl?.querySelector<HTMLElement>(".st-field-invalid, .st-field-error");
  if (!target) return;
  target.scrollIntoView({ block: "center", behavior: "smooth" });
  const focusable = target.matches("input, textarea, button")
    ? target
    : target.querySelector<HTMLElement>("input:not([type='hidden']), textarea, button");
  focusable?.focus({ preventScroll: true });
}

const logStorage = ref<LogStorageStats | null>(null);

const geoModeValue = computed({
  get: () => form.geoMode,
  set: (value: string) => {
    form.geoMode = value as RuntimeSettings["geoMode"];
  },
});

watch(
  [settingsDirty, dirtyCount],
  ([isDirty, count]) => emit("dirtyChange", isDirty, isDirty ? count : 0),
  { immediate: true },
);

onBeforeUnmount(() => emit("dirtyChange", false, 0));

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
    const [settings] = await Promise.all([api.getSettings(), loadLogStorage()]);
    commitSettings(settings);
    loaded.value = true;
  } catch (err) {
    const message = err instanceof Error ? err.message : t("未知错误");
    loadError.value = message;
    emit("notify", t("加载设置失败：{reason}", { reason: message }), "err");
  } finally {
    loadingSettings.value = false;
  }
}

function inRange(value: unknown, min: number, max: number): boolean {
  return typeof value === "number" && Number.isInteger(value) && value >= min && value <= max;
}

function collectSettingsErrors(): Record<string, string> {
  const f = form;
  const errors: Record<string, string> = {};
  if (f.rateLimitEnabled) {
    if (!inRange(f.rateLimitWindowSec, 1, 3600)) errors.rateLimitWindowSec = t("统计窗口需为 1–3600 秒");
    if (!inRange(f.rateLimitMax, 1, 100000)) errors.rateLimitMax = t("单 IP 请求上限需为 1–100000 的整数");
    if (f.autoBanEnabled) {
      if (!inRange(f.autoBanThreshold, 5, 100000)) errors.autoBanThreshold = t("触发限流次数需为 5–100000 的整数");
      if (!inRange(f.autoBanDurationMin, 1, 31536000)) errors.autoBanDurationMin = t("封禁时长需为 1–31536000 分钟");
    }
  }
  if (f.subIdRateLimitEnabled) {
    if (!inRange(f.subIdRateLimitWindowSec, 1, 3600)) errors.subIdRateLimitWindowSec = t("统计窗口需为 1–3600 秒");
    if (!inRange(f.subIdRateLimitMax, 1, 100000)) errors.subIdRateLimitMax = t("单订阅 ID 请求上限需为 1–100000 的整数");
  }
  if (!inRange(f.logRetentionDays, 1, 3650)) errors.logRetentionDays = t("日志最长保留天数需为 1–3650 的整数");
  if (!inRange(f.logMaxRows, 1000, 10000000)) errors.logMaxRows = t("日志最大保留条数需为 1000–10000000 的整数");
  if (f.trustProxy && !f.trustedProxies.trim()) {
    errors.trustedProxies = t("启用信任反向代理时，至少填写一个可信代理 IP 或网段");
  }
  if (!["online", "local", "auto", "off"].includes(f.geoMode)) errors.geoMode = t("归属地查询模式无效");
  if (f.geoMode === "local" && !f.geoLocalDbPath.trim()) {
    errors.geoLocalDbPath = t("「仅本地」模式需要填写本地 IP 数据库路径");
  }
  if (f.snapshotEnabled) {
    if (!inRange(f.snapshotRetentionDays, 1, 3650)) errors.snapshotRetentionDays = t("保留天数需为 1–3650 的整数");
    if (!inRange(f.snapshotMaxCount, 1, 100000)) errors.snapshotMaxCount = t("最多条数需为 1–100000 的整数");
    if (!inRange(f.snapshotMaxTotalMb, 1, 10240)) errors.snapshotMaxTotalMb = t("容量上限需为 1–10240 的整数（MB）");
  }
  return errors;
}

function settingsPayload(): RuntimeSettings {
  const f = form;
  const d = DEFAULT_SETTINGS;
  return {
    ...f,
    rateLimitWindowSec: inRange(f.rateLimitWindowSec, 1, 3600) ? f.rateLimitWindowSec : d.rateLimitWindowSec,
    rateLimitMax: inRange(f.rateLimitMax, 1, 100000) ? f.rateLimitMax : d.rateLimitMax,
    autoBanThreshold: inRange(f.autoBanThreshold, 5, 100000) ? f.autoBanThreshold : d.autoBanThreshold,
    autoBanDurationMin: inRange(f.autoBanDurationMin, 1, 31536000)
      ? f.autoBanDurationMin
      : d.autoBanDurationMin,
    subIdRateLimitWindowSec: inRange(f.subIdRateLimitWindowSec, 1, 3600)
      ? f.subIdRateLimitWindowSec
      : d.subIdRateLimitWindowSec,
    subIdRateLimitMax: inRange(f.subIdRateLimitMax, 1, 100000)
      ? f.subIdRateLimitMax
      : d.subIdRateLimitMax,
    snapshotRetentionDays: inRange(f.snapshotRetentionDays, 1, 3650)
      ? f.snapshotRetentionDays
      : d.snapshotRetentionDays,
    snapshotMaxCount: inRange(f.snapshotMaxCount, 1, 100000) ? f.snapshotMaxCount : d.snapshotMaxCount,
    snapshotMaxTotalMb: inRange(f.snapshotMaxTotalMb, 1, 10240)
      ? f.snapshotMaxTotalMb
      : d.snapshotMaxTotalMb,
  };
}

async function save() {
  if (saving.value || !settingsDirty.value) return;
  const errors = collectSettingsErrors();
  clearFieldErrors();
  Object.assign(fieldErrors, errors);
  saveError.value = "";
  if (Object.keys(errors).length > 0) {
    await focusFirstError();
    return;
  }
  saving.value = true;
  try {
    const saved = await api.saveSettings(settingsPayload());
    commitSettings(saved);
    emit("notify", t("设置已保存并立即生效"), "ok");
    void loadLogStorage();
  } catch (err) {
    const message = err instanceof Error ? err.message : t("未知错误");
    const field = /代理/.test(message)
      ? "trustedProxies"
      : /归属地|数据库路径|IP 数据库/.test(message)
        ? "geoLocalDbPath"
        : null;
    if (field) {
      clearFieldErrors();
      fieldErrors[field] = message;
      await focusFirstError();
    } else {
      saveError.value = message;
      await nextTick();
      document.getElementById("settings-form")?.scrollIntoView({ block: "start", behavior: "smooth" });
    }
  } finally {
    saving.value = false;
  }
}

function discardChanges() {
  if (saving.value || !settingsDirty.value) return;
  resetSettings();
  clearFieldErrors();
  saveError.value = "";
  emit("notify", t("已放弃未保存的更改"), "ok");
}

onMounted(() => {
  void loadSettings();
});
</script>

<template>
  <div class="st-page st-settings-page">
    <DraftSaveBar
      v-if="settingsDirty"
      :dirty="settingsDirty"
      :dirty-count="dirtyCount"
      :saving="saving"
      :hint="t('保存后立即生效，支持 Ctrl/⌘ + S 快捷保存')"
      :compact-hint="t('保存后立即生效')"
      :save-label="t('保存设置')"
      @save="save"
      @reset="discardChanges"
    />

    <UiPageLoading v-if="loadingSettings && !loaded" :label="t('正在加载设置...')" />

    <div
      v-else-if="loadError && !loaded"
      class="st-card flex flex-col items-center gap-3 px-5 py-14 text-center"
    >
      <p class="text-sm font-medium text-danger">{{ t("加载设置失败：{error}", { error: loadError }) }}</p>
      <UiButton @click="loadSettings" variant="quiet" size="sm">
        <RefreshCw class="h-3.5 w-3.5" />
        {{ t("重新加载") }}
      </UiButton>
    </div>

    <template v-else>
      <form id="settings-form" class="st-settings-grid" @submit.prevent="save">
        <el-alert
          v-if="saveError"
          :title="t('保存设置失败：{error}', { error: saveError })"
          type="error"
          :closable="false"
          show-icon
          class="st-el-alert lg:col-span-2"
        />

        <section id="settings-security" class="st-flat-section lg:col-span-2">
          <header class="st-flat-section-head">
            <div class="st-card-head-main">
              <span class="st-head-icon st-head-icon--blue"><Zap class="h-3.5 w-3.5" /></span>
              <h3 class="st-section-title">{{ t("访问防护") }}</h3>
            </div>
          </header>
          <div class="grid grid-cols-1 gap-3 lg:grid-cols-2">
            <div class="st-settings-block rounded-card border border-line bg-surface p-3.5">
              <div class="flex items-start justify-between gap-4">
                <div>
                  <h4 class="st-settings-block-title">{{ t("请求限流") }}</h4>
                  <p class="st-settings-block-desc">{{ t("限制单个客户端 IP 的请求速率，超出返回 429") }}</p>
                </div>
                <div class="flex shrink-0 items-center gap-2.5">
                  <UiSwitch v-model="form.rateLimitEnabled" :label="t('启用请求限流')" />
                </div>
              </div>
              <div v-if="form.rateLimitEnabled" class="mt-3 grid grid-cols-2 gap-3">
                <div>
                  <label class="st-label st-label--required">{{ t("统计窗口（秒）") }}</label>
                  <el-input-number
                    v-model="form.rateLimitWindowSec"
                    :aria-label="t('统计窗口（秒）')"
                    :min="1"
                    :max="3600"
                    :disabled="!form.rateLimitEnabled"
                    class="st-el-number mono"
                    :class="{ 'st-field-invalid': Boolean(fieldErrors.rateLimitWindowSec) }"
                    :aria-invalid="Boolean(fieldErrors.rateLimitWindowSec)"
                  />
                  <p v-if="fieldErrors.rateLimitWindowSec" class="st-field-error" role="alert">
                    {{ fieldErrors.rateLimitWindowSec }}
                  </p>
                </div>
                <div>
                  <label class="st-label st-label--required">{{ t("单 IP 请求上限") }}</label>
                  <el-input-number
                    v-model="form.rateLimitMax"
                    :aria-label="t('单 IP 请求上限')"
                    :min="1"
                    :max="100000"
                    :disabled="!form.rateLimitEnabled"
                    class="st-el-number mono"
                    :class="{ 'st-field-invalid': Boolean(fieldErrors.rateLimitMax) }"
                    :aria-invalid="Boolean(fieldErrors.rateLimitMax)"
                  />
                  <p v-if="fieldErrors.rateLimitMax" class="st-field-error" role="alert">
                    {{ fieldErrors.rateLimitMax }}
                  </p>
                </div>
              </div>
            </div>

            <div class="st-settings-block rounded-card border border-line bg-surface p-3.5">
              <div class="flex items-start justify-between gap-4">
                <div>
                  <h4 class="st-settings-block-title">{{ t("自动封禁") }}</h4>
                  <p class="st-settings-block-desc">{{ t("频繁触发限流后自动临时封禁客户端 IP") }}</p>
                </div>
                <div class="flex shrink-0 items-center gap-2.5">
                  <UiSwitch
                    v-model="form.autoBanEnabled"
                    :disabled="!form.rateLimitEnabled"
                    :label="t('启用自动封禁')"
                  />
                </div>
              </div>
              <div v-if="form.rateLimitEnabled && form.autoBanEnabled" class="mt-3 grid grid-cols-2 gap-3">
                <div>
                  <label class="st-label st-label--required">{{ t("触发限流次数") }}</label>
                  <el-input-number
                    v-model="form.autoBanThreshold"
                    :aria-label="t('触发限流次数')"
                    :min="5"
                    :max="100000"
                    :disabled="!form.rateLimitEnabled || !form.autoBanEnabled"
                    class="st-el-number mono"
                    :class="{ 'st-field-invalid': Boolean(fieldErrors.autoBanThreshold) }"
                    :aria-invalid="Boolean(fieldErrors.autoBanThreshold)"
                  />
                  <p v-if="fieldErrors.autoBanThreshold" class="st-field-error" role="alert">
                    {{ fieldErrors.autoBanThreshold }}
                  </p>
                </div>
                <div>
                  <label class="st-label st-label--required">{{ t("封禁时长（分钟）") }}</label>
                  <el-input-number
                    v-model="form.autoBanDurationMin"
                    :aria-label="t('封禁时长（分钟）')"
                    :min="1"
                    :disabled="!form.rateLimitEnabled || !form.autoBanEnabled"
                    class="st-el-number mono"
                    :class="{ 'st-field-invalid': Boolean(fieldErrors.autoBanDurationMin) }"
                    :aria-invalid="Boolean(fieldErrors.autoBanDurationMin)"
                  />
                  <p v-if="fieldErrors.autoBanDurationMin" class="st-field-error" role="alert">
                    {{ fieldErrors.autoBanDurationMin }}
                  </p>
                </div>
              </div>
            </div>

            <div class="st-settings-block rounded-card border border-line bg-surface p-3.5">
              <div class="flex items-start justify-between gap-4">
                <div>
                  <h4 class="st-settings-block-title">{{ t("订阅 ID 限流") }}</h4>
                  <p class="st-settings-block-desc">{{ t("按订阅 ID 单独限制请求速率") }}</p>
                </div>
                <div class="flex shrink-0 items-center gap-2.5">
                  <UiSwitch
                    v-model="form.subIdRateLimitEnabled"
                    :label="t('启用订阅 ID 限流')"
                  />
                </div>
              </div>
              <div v-if="form.subIdRateLimitEnabled" class="mt-3 grid grid-cols-2 gap-3">
                <div>
                  <label class="st-label st-label--required">{{ t("统计窗口（秒）") }}</label>
                  <el-input-number
                    v-model="form.subIdRateLimitWindowSec"
                    :aria-label="t('订阅 ID 统计窗口（秒）')"
                    :min="1"
                    :max="3600"
                    :disabled="!form.subIdRateLimitEnabled"
                    class="st-el-number mono"
                    :class="{ 'st-field-invalid': Boolean(fieldErrors.subIdRateLimitWindowSec) }"
                    :aria-invalid="Boolean(fieldErrors.subIdRateLimitWindowSec)"
                  />
                  <p v-if="fieldErrors.subIdRateLimitWindowSec" class="st-field-error" role="alert">
                    {{ fieldErrors.subIdRateLimitWindowSec }}
                  </p>
                </div>
                <div>
                  <label class="st-label st-label--required">{{ t("单订阅 ID 请求上限") }}</label>
                  <el-input-number
                    v-model="form.subIdRateLimitMax"
                    :aria-label="t('单订阅 ID 请求上限')"
                    :min="1"
                    :max="100000"
                    :disabled="!form.subIdRateLimitEnabled"
                    class="st-el-number mono"
                    :class="{ 'st-field-invalid': Boolean(fieldErrors.subIdRateLimitMax) }"
                    :aria-invalid="Boolean(fieldErrors.subIdRateLimitMax)"
                  />
                  <p v-if="fieldErrors.subIdRateLimitMax" class="st-field-error" role="alert">
                    {{ fieldErrors.subIdRateLimitMax }}
                  </p>
                </div>
              </div>
            </div>

            <div class="st-settings-block rounded-card border border-line bg-surface p-3.5">
              <div class="flex items-start justify-between gap-4">
                <div>
                  <h4 class="st-settings-block-title">{{ t("反向代理 IP 透传") }}</h4>
                  <p class="st-settings-block-desc">{{ t("从可信代理获取真实客户端 IP") }}</p>
                </div>
                <div class="flex shrink-0 items-center gap-2.5">
                  <UiSwitch v-model="form.trustProxy" :label="t('信任反向代理请求头')" />
                </div>
              </div>
              <div v-if="form.trustProxy" class="mt-3">
                <label class="st-label st-label--required">{{ t("可信代理 IP / 网段") }}</label>
                <el-input
                  v-model="form.trustedProxies"
                  :aria-label="t('可信代理 IP / 网段')"
                  :placeholder="t('例如 127.0.0.1, 192.168.1.0/24')"
                  class="mono"
                  :class="{ 'st-field-invalid': Boolean(fieldErrors.trustedProxies) }"
                  :aria-invalid="Boolean(fieldErrors.trustedProxies)"
                />
                <p v-if="fieldErrors.trustedProxies" class="st-field-error" role="alert">
                  {{ fieldErrors.trustedProxies }}
                </p>
                <p v-else class="st-hint">
                  {{ t("只信任列表中的反向代理传来的客户端 IP 头，支持单个 IP 或网段（例如 192.168.1.0/24），多个用逗号分隔；没有反向代理时请保持关闭。") }}
                </p>
              </div>
            </div>
          </div>
        </section>

        <section id="settings-geo" class="st-card st-settings-section">
          <header class="st-settings-section-head">
            <div class="st-settings-head-main">
              <span class="st-head-icon st-head-icon--blue"><MapPin class="h-3.5 w-3.5" /></span>
              <h3>{{ t("IP 归属地") }}</h3>
            </div>
          </header>
          <div class="st-settings-section-body">
            <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
              <div>
                <label class="st-label">{{ t("查询模式") }}</label>
                <UiSelect
                  v-model="geoModeValue"
                  :options="GEO_MODE_OPTIONS"
                  :aria-label="t('IP 归属地查询模式')"
                  :class="{ 'st-field-invalid': Boolean(fieldErrors.geoMode) }"
                  :aria-invalid="Boolean(fieldErrors.geoMode)"
                />
                <p v-if="fieldErrors.geoMode" class="st-field-error" role="alert">{{ fieldErrors.geoMode }}</p>
              </div>
              <div>
                <label class="st-label" :class="{ 'st-label--required': form.geoMode === 'local' }">{{ t("本地 IP 数据库路径") }}</label>
                <el-input
                  v-model="form.geoLocalDbPath"
                  :aria-label="t('本地 IP 数据库路径')"
                  class="mono"
                  placeholder="/data/GeoLite2-City.mmdb"
                  :class="{ 'st-field-invalid': Boolean(fieldErrors.geoLocalDbPath) }"
                  :aria-invalid="Boolean(fieldErrors.geoLocalDbPath)"
                />
                <p v-if="fieldErrors.geoLocalDbPath" class="st-field-error" role="alert">
                  {{ fieldErrors.geoLocalDbPath }}
                </p>
                <p v-else class="st-hint">{{ t("MaxMind GeoLite2 等 .mmdb 文件（支持 IPv4/IPv6）；仅「仅本地」模式必填") }}</p>
              </div>
            </div>
            <p class="st-hint">
              {{ t("在线：优先查外部接口；本地优先：先查本地库，未命中再请求外部；仅本地：完全不请求外部；关闭：只显示已有缓存与内网标注。") }}
            </p>
          </div>
        </section>

        <section id="settings-snapshot" class="st-card st-settings-section">
          <header class="st-settings-section-head">
            <div class="st-settings-head-main">
              <span class="st-head-icon st-head-icon--green"><Layers class="h-3.5 w-3.5" /></span>
              <h3>{{ t("订阅快照") }}</h3>
            </div>
          </header>
          <div class="st-settings-section-body">
            <div class="flex items-start justify-between gap-4">
              <div>
                <h4 class="st-settings-block-title">{{ t("保存订阅快照") }}</h4>
                <p class="st-settings-block-desc">{{ t("保存可识别的订阅响应原文并解析节点，相同内容会自动去重") }}</p>
              </div>
              <div class="flex shrink-0 items-center gap-2.5">
                <UiSwitch v-model="form.snapshotEnabled" :label="t('启用订阅快照')" />
              </div>
            </div>
            <div v-if="form.snapshotEnabled" class="mt-3 grid grid-cols-3 gap-2 sm:gap-3">
              <div>
                <label class="st-label st-label--required">{{ t("保留天数") }}</label>
                <el-input-number
                  v-model="form.snapshotRetentionDays"
                  :aria-label="t('订阅快照保留天数')"
                  :min="1"
                  :max="3650"
                  class="st-el-number mono"
                  :class="{ 'st-field-invalid': Boolean(fieldErrors.snapshotRetentionDays) }"
                  :aria-invalid="Boolean(fieldErrors.snapshotRetentionDays)"
                />
                <p v-if="fieldErrors.snapshotRetentionDays" class="st-field-error" role="alert">
                  {{ fieldErrors.snapshotRetentionDays }}
                </p>
              </div>
              <div>
                <label class="st-label st-label--required">{{ t("最多条数") }}</label>
                <el-input-number
                  v-model="form.snapshotMaxCount"
                  :aria-label="t('订阅快照最多条数')"
                  :min="1"
                  :max="100000"
                  class="st-el-number mono"
                  :class="{ 'st-field-invalid': Boolean(fieldErrors.snapshotMaxCount) }"
                  :aria-invalid="Boolean(fieldErrors.snapshotMaxCount)"
                />
                <p v-if="fieldErrors.snapshotMaxCount" class="st-field-error" role="alert">
                  {{ fieldErrors.snapshotMaxCount }}
                </p>
              </div>
              <div>
                <label class="st-label st-label--required">{{ t("容量（MB）") }}</label>
                <el-input-number
                  v-model="form.snapshotMaxTotalMb"
                  :aria-label="t('订阅快照容量上限（MB）')"
                  :min="1"
                  :max="10240"
                  class="st-el-number mono"
                  :class="{ 'st-field-invalid': Boolean(fieldErrors.snapshotMaxTotalMb) }"
                  :aria-invalid="Boolean(fieldErrors.snapshotMaxTotalMb)"
                />
                <p v-if="fieldErrors.snapshotMaxTotalMb" class="st-field-error" role="alert">
                  {{ fieldErrors.snapshotMaxTotalMb }}
                </p>
              </div>
            </div>
            <p class="st-hint">
              {{ t("压缩存储，配置加密密钥后额外加密；单条超过 4 MiB 跳过。可在「订阅」详情中查看和下载。") }}
            </p>
          </div>
        </section>

        <section id="settings-data" class="st-card st-settings-section lg:col-span-2">
          <header class="st-settings-section-head">
            <div class="st-settings-head-main">
              <span class="st-head-icon st-head-icon--amber"><Database class="h-3.5 w-3.5" /></span>
              <h3>{{ t("日志保留") }}</h3>
            </div>
          </header>
          <div class="st-settings-section-body">
            <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
              <div>
                <label class="st-label st-label--required">{{ t("日志最长保留天数") }}</label>
                <el-input-number
                  v-model="form.logRetentionDays"
                  :aria-label="t('日志最长保留天数')"
                  :min="1"
                  :max="3650"
                  class="st-el-number mono"
                  :class="{ 'st-field-invalid': Boolean(fieldErrors.logRetentionDays) }"
                  :aria-invalid="Boolean(fieldErrors.logRetentionDays)"
                />
                <p v-if="fieldErrors.logRetentionDays" class="st-field-error" role="alert">
                  {{ fieldErrors.logRetentionDays }}
                </p>
              </div>
              <div>
                <label class="st-label st-label--required">{{ t("日志最大保留条数") }}</label>
                <el-input-number
                  v-model="form.logMaxRows"
                  :aria-label="t('日志最大保留条数')"
                  :min="1000"
                  :max="10000000"
                  class="st-el-number mono"
                  :class="{ 'st-field-invalid': Boolean(fieldErrors.logMaxRows) }"
                  :aria-invalid="Boolean(fieldErrors.logMaxRows)"
                />
                <p v-if="fieldErrors.logMaxRows" class="st-field-error" role="alert">
                  {{ fieldErrors.logMaxRows }}
                </p>
              </div>
            </div>
            <div
              v-if="logStorage"
              class="mt-4 flex flex-wrap items-center gap-x-4 gap-y-1.5 rounded-field border border-line bg-soft px-3 py-2 text-[11px] text-ink-3"
            >
              <span>{{ t("当前日志") }} <strong class="mono text-ink">{{ logStorage.totalLogs.toLocaleString() }}</strong> {{ t("条") }}</span>
              <span>{{ t("最早") }} <span class="mono text-ink-2">{{ logStorage.oldestTs ? formatTime(logStorage.oldestTs) : "—" }}</span></span>
              <span>{{ t("最新") }} <span class="mono text-ink-2">{{ logStorage.newestTs ? formatTime(logStorage.newestTs) : "—" }}</span></span>
              <span>{{ t("数据库占用") }} <span class="mono text-ink-2">{{ formatBytes(logStorage.databaseBytes) }}</span></span>
              <span>{{ t("每 {interval}自动清理", { interval: formatInterval(logStorage.cleanupIntervalSec) }) }}</span>
              <span v-if="logStorage.expiredLogs + logStorage.overLimitLogs > 0" class="font-medium text-warn">
                {{ t("待清理 {count} 条", { count: (logStorage.expiredLogs + logStorage.overLimitLogs).toLocaleString(localeTag()) }) }}
              </span>
            </div>
            <p class="st-hint">{{ t("详细占用与清理见「系统 → 存储与数据」。") }}</p>
          </div>
        </section>

        <section id="settings-converters" class="st-card st-settings-section lg:col-span-2">
          <header class="st-settings-section-head">
            <div class="st-settings-head-main">
              <span class="st-head-icon st-head-icon--blue"><Layers class="h-3.5 w-3.5" /></span>
              <h3>{{ t("转换器设置") }}</h3>
            </div>
            <UiButton type="button" variant="quiet" size="sm" @click="emit('openConverters')">
              {{ t("前往转换器") }}
            </UiButton>
          </header>
        </section>
      </form>
    </template>
  </div>
</template>
