<script setup lang="ts">
import { localeTag, t } from "@shared/i18n";
import type {
  LogStorageStats,
  RegionDiagnosticEntry,
  RegionPolicyReport,
  RuntimeSettings,
} from "@shared/types";
import { Database, Globe2, Layers, MapPin, RefreshCw, Zap } from "lucide-vue-next";
import { computed, nextTick, onBeforeUnmount, onMounted, reactive, ref, watch } from "vue";
import { api } from "../api";
import { useDraft } from "../composables/useDraft";
import { formatBytes, formatInterval, formatTime } from "../format";
import { DEFAULT_SETTINGS } from "../settingsDefaults";
import DraftSaveBar from "./ui/DraftSaveBar.vue";
import UiButton from "./ui/UiButton.vue";
import UiDialog from "./ui/UiDialog.vue";
import UiPageLoading from "./ui/UiPageLoading.vue";
import UiScrollArea from "./ui/UiScrollArea.vue";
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

const BUILTIN_FETCH_MODE_OPTIONS = computed(() => [
  { value: "auto", label: t("自动（配置公开基址则自托管，否则镜像上游）") },
  { value: "self_hosted", label: t("自托管（Subgate 公开路由）") },
  { value: "mirror", label: t("镜像上游 ACL4SSR") },
]);

const CONFLICT_POLICY_OPTIONS = computed(() => [
  { value: "name_first", label: t("名称优先（推荐）") },
  { value: "geo_first", label: t("服务器归属地优先") },
]);

const regionPriorityText = ref("");

function parseRegionPriority(raw: string): string[] {
  const seen = new Set<string>();
  const out: string[] = [];
  for (const token of raw.split(/[\s,，|;；]+/)) {
    const code = token.trim().toUpperCase();
    if (!code || seen.has(code)) continue;
    seen.add(code);
    out.push(code);
  }
  return out;
}

function onPriorityInput(value: string) {
  regionPriorityText.value = value;
  form.regionPriority = parseRegionPriority(value);
  delete fieldErrors.regionPriority;
  saveError.value = "";
}

function syncPriorityText() {
  regionPriorityText.value = (form.regionPriority ?? []).join(", ");
}

const diagnosticsOpen = ref(false);
const diagnosticsLoading = ref(false);
const diagnosticsError = ref("");
const diagnosticsEntries = ref<RegionDiagnosticEntry[]>([]);

async function loadDiagnostics() {
  diagnosticsLoading.value = true;
  diagnosticsError.value = "";
  try {
    const result = await api.regionDiagnostics();
    diagnosticsEntries.value = Array.isArray(result.entries) ? result.entries : [];
  } catch (err) {
    diagnosticsError.value = err instanceof Error ? err.message : t("未知错误");
  } finally {
    diagnosticsLoading.value = false;
  }
}

function openDiagnostics() {
  diagnosticsOpen.value = true;
  void loadDiagnostics();
}

function countryEntries(report: RegionPolicyReport): Array<{ code: string; count: number }> {
  return Object.entries(report.countryCounts ?? {})
    .map(([code, count]) => ({ code, count: Number(count) }))
    .sort((left, right) => right.count - left.count || left.code.localeCompare(right.code));
}

function countryFlag(code: string): string {
  return [...code.toUpperCase()]
    .map((ch) => String.fromCodePoint(0x1f1e6 + ch.charCodeAt(0) - 65))
    .join("");
}

function nameMatchCount(report: RegionPolicyReport): number {
  const counts = report.sourceCounts;
  return counts.nameFlag + counts.nameStrong + counts.nameWeak;
}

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
  "publicBaseUrl",
  "regionPriority",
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
    if (form.geoMode !== "local") delete fieldErrors.geoLocalDbPath;
    saveError.value = "";
  },
);

async function scrollToFirstError() {
  await nextTick();
  const formEl = document.getElementById("settings-form");
  const target = formEl?.querySelector<HTMLElement>(".st-field-invalid, .st-field-error");
  if (!target) return;
  target.scrollIntoView({ block: "center", behavior: "smooth" });
}

const logStorage = ref<LogStorageStats | null>(null);

const geoModeValue = computed({
  get: () => form.geoMode,
  set: (value: string) => {
    form.geoMode = value as RuntimeSettings["geoMode"];
  },
});

const builtinFetchModeValue = computed({
  get: () => form.builtinFetchMode,
  set: (value: string) => {
    form.builtinFetchMode = value as RuntimeSettings["builtinFetchMode"];
  },
});

const regionConflictValue = computed({
  get: () => form.regionPolicyConflict,
  set: (value: string) => {
    form.regionPolicyConflict = value as RuntimeSettings["regionPolicyConflict"];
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
    commitSettings({ ...DEFAULT_SETTINGS, ...settings });
    syncPriorityText();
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
  const publicBase = f.publicBaseUrl.trim();
  if (publicBase) {
    let valid = false;
    if (publicBase.length <= 512) {
      try {
        const url = new URL(publicBase);
        valid =
          (url.protocol === "http:" || url.protocol === "https:") &&
          Boolean(url.hostname) &&
          !url.username &&
          !url.password &&
          !url.search &&
          !url.hash &&
          (url.pathname === "/" || url.pathname === "");
      } catch {
        valid = false;
      }
    }
    if (!valid) {
      errors.publicBaseUrl = t("公开访问基址需为 http(s)://域名[:端口] 格式，不要带路径或参数（最多 512 个字符）");
    }
  }
  const priorityCodes = parseRegionPriority(regionPriorityText.value);
  if (priorityCodes.some((code) => !/^[A-Z]{2}$/.test(code))) {
    errors.regionPriority = t("地区优先级需为以逗号分隔的两位 ISO 地区代码（如 HK, US, DE）");
  }
  if (!["online", "local", "auto", "off"].includes(f.geoMode)) errors.geoMode = t("归属地查询模式无效");
  if (f.geoMode === "local" && !f.geoLocalDbPath.trim()) {
    errors.geoLocalDbPath = t("「仅本地」模式需要填写本地 IP 数据库路径");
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
    publicBaseUrl: f.publicBaseUrl.trim(),
    regionPriority: parseRegionPriority(regionPriorityText.value),
  };
}

async function save() {
  if (saving.value || !settingsDirty.value) return;
  const errors = collectSettingsErrors();
  clearFieldErrors();
  Object.assign(fieldErrors, errors);
  saveError.value = "";
  if (Object.keys(errors).length > 0) {
    await scrollToFirstError();
    return;
  }
  saving.value = true;
  try {
    const saved = await api.saveSettings(settingsPayload());
    commitSettings(saved);
    syncPriorityText();
    emit("notify", t("设置已保存并立即生效"), "ok");
    void loadLogStorage();
  } catch (err) {
    const message = err instanceof Error ? err.message : t("未知错误");
    const field = /代理/.test(message)
      ? "trustedProxies"
      : /公开.*基址|公开访问基址/.test(message)
        ? "publicBaseUrl"
        : /地区优先级|地区代码/.test(message)
          ? "regionPriority"
          : /归属地|数据库路径|IP 数据库/.test(message)
            ? "geoLocalDbPath"
            : null;
    if (field) {
      clearFieldErrors();
      fieldErrors[field] = message;
      await scrollToFirstError();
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
  syncPriorityText();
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

        <section id="settings-regions" class="st-card st-settings-section lg:col-span-2">
          <header class="st-settings-section-head">
            <div class="st-settings-head-main">
              <span class="st-head-icon st-head-icon--blue"><Globe2 class="h-3.5 w-3.5" /></span>
              <h3>{{ t("内置规则与地区识别") }}</h3>
            </div>
            <UiButton type="button" variant="quiet" size="sm" @click="openDiagnostics">
              <RefreshCw class="h-3.5 w-3.5" />
              {{ t("查看最近诊断") }}
            </UiButton>
          </header>
          <div class="st-settings-section-body space-y-3">
            <div class="grid grid-cols-1 gap-3 lg:grid-cols-2">
              <div class="st-settings-block rounded-card border border-line bg-surface p-3.5">
                <div class="flex items-start justify-between gap-4">
                  <div>
                    <h4 class="st-settings-block-title">{{ t("启用内置规则") }}</h4>
                    <p class="st-settings-block-desc">{{ t("允许公开页使用内置的 Subgate 通用规则及网关侧动态地区分组") }}</p>
                  </div>
                  <div class="flex shrink-0 items-center gap-2.5">
                    <UiSwitch v-model="form.builtinRulesEnabled" :label="t('启用内置规则')" />
                  </div>
                </div>
              </div>
              <div class="st-settings-block rounded-card border border-line bg-surface p-3.5">
                <div class="flex items-start justify-between gap-4">
                  <div>
                    <h4 class="st-settings-block-title">{{ t("节点归属地补位") }}</h4>
                    <p class="st-settings-block-desc">{{ t("节点名称无法判断地区时，按节点服务器 IP 归属地补位；沿用上方 IP 归属地查询模式") }}</p>
                  </div>
                  <div class="flex shrink-0 items-center gap-2.5">
                    <UiSwitch v-model="form.regionPolicyGeoFallback" :label="t('启用节点归属地补位')" />
                  </div>
                </div>
              </div>
            </div>
            <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
              <div>
                <label class="st-label">{{ t("内置规则拉取方式") }}</label>
                <UiSelect v-model="builtinFetchModeValue" :options="BUILTIN_FETCH_MODE_OPTIONS" :aria-label="t('内置规则拉取方式')" />
                <p class="st-hint">{{ t("自动模式：填写公开访问基址时由本站提供静态基座，否则镜像上游 ACL4SSR 地址") }}</p>
              </div>
              <div>
                <label class="st-label">{{ t("名称与归属地冲突策略") }}</label>
                <UiSelect v-model="regionConflictValue" :options="CONFLICT_POLICY_OPTIONS" :aria-label="t('名称与归属地冲突策略')" />
                <p class="st-hint">{{ t("名称优先：旗帜或完整国名优先，仅弱信号或无信号时采用服务器归属地；归属地优先：服务器所在国覆盖名称") }}</p>
              </div>
              <div>
                <label class="st-label">{{ t("公开访问基址") }}</label>
                <el-input
                  v-model="form.publicBaseUrl"
                  :aria-label="t('公开访问基址')"
                  class="mono"
                  placeholder="https://sub.example.com"
                  :class="{ 'st-field-invalid': Boolean(fieldErrors.publicBaseUrl) }"
                  :aria-invalid="Boolean(fieldErrors.publicBaseUrl)"
                />
                <p v-if="fieldErrors.publicBaseUrl" class="st-field-error" role="alert">{{ fieldErrors.publicBaseUrl }}</p>
                <p v-else class="st-hint">{{ t("用于生成内置规则配置地址；留空时使用内置标识地址并镜像到上游") }}</p>
              </div>
              <div>
                <label class="st-label">{{ t("地区分组优先级") }}</label>
                <el-input
                  :model-value="regionPriorityText"
                  :aria-label="t('地区分组优先级')"
                  class="mono"
                  placeholder="HK, TW, JP, SG, US, DE"
                  :class="{ 'st-field-invalid': Boolean(fieldErrors.regionPriority) }"
                  :aria-invalid="Boolean(fieldErrors.regionPriority)"
                  @update:model-value="onPriorityInput"
                />
                <p v-if="fieldErrors.regionPriority" class="st-field-error" role="alert">{{ fieldErrors.regionPriority }}</p>
                <p v-else class="st-hint">{{ t("以逗号分隔的两位 ISO 地区代码，仅调整新建地区组的顺序；留空使用内置顺序") }}</p>
              </div>
            </div>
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
            <p class="st-hint">{{ t("详细占用与清理见「安全与维护 → 存储与数据」。") }}</p>
          </div>
        </section>

        <section id="settings-converters" class="st-card st-settings-section lg:col-span-2">
          <header class="st-settings-section-head">
            <div class="st-settings-head-main">
              <span class="st-head-icon st-head-icon--blue"><Layers class="h-3.5 w-3.5" /></span>
              <h3>{{ t("转换器设置") }}</h3>
            </div>
            <UiButton type="button" variant="quiet" size="sm" @click="emit('openConverters')">
              {{ t("前往托管转换器") }}
            </UiButton>
          </header>
        </section>
      </form>
    </template>

    <UiDialog
      :open="diagnosticsOpen"
      size="lg"
      :title="t('地区识别诊断')"
      :description="t('仅保留最近 24 次内置规则转换的聚合统计，数据仅存于内存，不包含节点名称或服务器地址。')"
      @update:open="(value) => !value && (diagnosticsOpen = false)"
    >
      <div v-if="diagnosticsLoading" class="py-8 text-center text-sm text-ink-3">{{ t("正在加载诊断...") }}</div>
      <div v-else-if="diagnosticsError" class="flex flex-col items-center gap-3 py-8 text-center">
        <p class="text-sm text-danger">{{ t("加载诊断失败：{error}", { error: diagnosticsError }) }}</p>
        <UiButton type="button" variant="quiet" size="sm" @click="loadDiagnostics">{{ t("重试") }}</UiButton>
      </div>
      <div v-else-if="!diagnosticsEntries.length" class="py-8 text-center text-sm text-ink-3">
        {{ t("暂无诊断记录。使用公开页选择「Subgate 通用规则」并完成一次 Clash 转换后，这里会显示识别统计。") }}
      </div>
      <UiScrollArea v-else class="max-h-[60vh]" axis="y">
        <ul class="space-y-2.5 p-0.5">
          <li
            v-for="(entry, index) in diagnosticsEntries"
            :key="entry.ts + '-' + index"
            class="rounded-field border border-line bg-surface p-3"
          >
            <div class="flex flex-wrap items-center justify-between gap-2">
              <strong class="text-sm text-ink">{{ formatTime(entry.ts) }}</strong>
              <span class="mono text-[11px] text-ink-3">{{ entry.report.ruleId ?? "" }} · {{ entry.report.durationMs }} ms</span>
            </div>
            <div v-if="countryEntries(entry.report).length" class="mt-2 flex flex-wrap gap-1.5">
              <el-tag v-for="item in countryEntries(entry.report)" :key="item.code" class="st-pill st-pill--compact">
                {{ countryFlag(item.code) }} {{ item.code }} × {{ item.count }}
              </el-tag>
            </div>
            <dl class="mt-2 grid grid-cols-2 gap-1 text-xs text-ink-3 sm:grid-cols-4">
              <div>{{ t("新建分组") }}: {{ entry.report.groupsCreated.length }}</div>
              <div>{{ t("更新分组") }}: {{ entry.report.groupsUpdated }}</div>
              <div>{{ t("移除分组") }}: {{ entry.report.groupsRemoved }}</div>
              <div>{{ t("名称识别") }}: {{ nameMatchCount(entry.report) }}</div>
              <div>{{ t("归属地补位") }}: {{ entry.report.sourceCounts.serverGeo }}</div>
              <div>{{ t("冲突") }}: {{ entry.report.conflicts }}</div>
              <div>{{ t("未识别") }}: {{ entry.report.unmatched }}</div>
              <div>{{ t("归属地查询") }}: {{ entry.report.geoLookups }}</div>
              <div>{{ t("缓存命中") }}: {{ entry.report.geoCacheHits }}</div>
              <div>{{ t("降级") }}: {{ entry.report.geoDegraded ? t("是") : t("否") }}</div>
            </dl>
            <p v-if="entry.report.groupsCreated.length" class="mt-1.5 break-words text-xs text-ink-2">
              {{ t("新建分组：{groups}", { groups: entry.report.groupsCreated.join(", ") }) }}
            </p>
            <p v-if="entry.report.fallbackReason" class="mt-1 text-xs text-ink-3">
              {{ t("回退原因：{reason}", { reason: entry.report.fallbackReason }) }}
            </p>
          </li>
        </ul>
      </UiScrollArea>
      <template #footer>
        <UiButton type="button" variant="quiet" size="sm" :loading="diagnosticsLoading" @click="loadDiagnostics">{{ t("刷新") }}</UiButton>
        <UiButton type="button" variant="primary" size="sm" @click="diagnosticsOpen = false">{{ t("关闭") }}</UiButton>
      </template>
    </UiDialog>
  </div>
</template>
