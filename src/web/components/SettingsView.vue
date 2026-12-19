<script setup lang="ts">
import type { BackupInfo, LogStorageStats, RuntimeSettings } from "@shared/types";
import { Archive, Braces, Database, RefreshCw, Tag, Zap } from "lucide-vue-next";
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { api } from "../api";
import { useDraft } from "../composables/useDraft";
import { formatBytes, formatTime } from "../format";
import DraftSaveBar from "./ui/DraftSaveBar.vue";
import UiSwitch from "./ui/UiSwitch.vue";
import UiButton from "./ui/UiButton.vue";

const props = defineProps<{
  version?: string;
}>();

const emit = defineEmits<{
  notify: [msg: string, tone?: "ok" | "err"];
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

const creatingBackup = ref(false);
const backups = ref<BackupInfo[]>([]);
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
    emit("notify", "设置已保存并立即生效", "ok");
    void loadLogStorage();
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
  } catch (err) {
    emit("notify", `备份失败：${err instanceof Error ? err.message : "未知错误"}`, "err");
  } finally {
    creatingBackup.value = false;
  }
}

onMounted(() => {
  void loadSettings();
  void loadLogStorage();
  void loadBackups();
});
</script>

<template>
  <div class="st-page st-settings-page">
    <DraftSaveBar
      v-if="settingsDirty"
      :dirty="settingsDirty"
      :dirty-count="dirtyCount"
      :saving="saving"
      hint="保存后立即生效 · 可按 Ctrl/⌘ + S 快速保存"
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
      <UiButton @click="loadSettings" variant="quiet" size="sm">
        <RefreshCw class="h-3.5 w-3.5" />
        重新加载
      </UiButton>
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
              <p>自动分析订阅地址中的令牌与长随机参数值，用于日志、订阅统计、黑名单与限流</p>
            </div>
          </header>
          <div class="st-settings-section-body space-y-4">
            <p
              class="rounded-field border border-line bg-soft px-3.5 py-3 text-xs leading-relaxed text-ink-3"
            >
              默认会自动识别订阅地址路径中的随机令牌（如
              <code class="st-code">/heiying/f400c5…</code>）、长随机参数值、常见短链路径（<code class="st-code">/s/</code>、<code class="st-code">/sub/</code>、<code class="st-code">/link/</code>、<code class="st-code">/profile/</code>）及下方配置的参数名，无需为每个服务商单独写规则。
            </p>
            <div>
              <label class="st-label">参数名（用英文逗号分隔）</label>
              <input
                v-model="form.subIdParamsText"
                type="text"
                placeholder="id, sub_id, token, sub, key"
                class="field mono"
              />
              <p class="st-hint">例如 id, token, sub；未列出的参数名若值为长随机串也会自动识别</p>
            </div>
            <div>
              <label class="st-label">自定义正则（可选）</label>
              <input
                v-model="form.subIdRegex"
                type="text"
                placeholder="例如 /client/subscribe/([A-Za-z0-9]+)"
                class="field mono"
              />
              <p class="st-hint">取括号内匹配内容；留空时使用参数名与自动令牌规则</p>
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
                  <UiButton :disabled="creatingBackup" @click="createBackup" variant="quiet" size="sm" class="shrink-0">
                    <Archive class="h-3.5 w-3.5" />
                    {{ creatingBackup ? "备份中..." : "立即备份" }}
                  </UiButton>
                </div>
              </div>
            </div>
          </div>
        </section>
      </form>
    </template>
  </div>
</template>
