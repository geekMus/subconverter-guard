<script setup lang="ts">
import type { LogStorageStats, RuntimeSettings } from "@shared/types";
import { Database, Layers, MapPin, RefreshCw, Tag, Zap } from "lucide-vue-next";
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { api } from "../api";
import { useDraft } from "../composables/useDraft";
import { formatBytes, formatInterval, formatTime } from "../format";
import DraftSaveBar from "./ui/DraftSaveBar.vue";
import UiSelect from "./ui/UiSelect.vue";
import UiSwitch from "./ui/UiSwitch.vue";
import UiButton from "./ui/UiButton.vue";

const props = defineProps<{
  version?: string;
}>();

const emit = defineEmits<{
  notify: [msg: string, tone?: "ok" | "err"];
  dirtyChange: [dirty: boolean, count: number];
  openConverters: [];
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
  subIdRateLimitEnabled: false,
  subIdRateLimitMax: 120,
  subIdRateLimitWindowSec: 60,
  trustProxy: false,
  trustedProxies: "127.0.0.1,::1",
  versionProvider: "",
  geoMode: "online",
  geoLocalDbPath: "",
  snapshotEnabled: true,
  snapshotRetentionDays: 30,
  snapshotMaxCount: 1000,
  snapshotMaxTotalMb: 200,
};

const GEO_MODE_OPTIONS = [
  { value: "online", label: "在线查询（默认）" },
  { value: "auto", label: "本地优先，在线回退" },
  { value: "local", label: "仅本地 MMDB" },
  { value: "off", label: "关闭（仅显示缓存）" },
];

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

const logStorage = ref<LogStorageStats | null>(null);

const geoModeValue = computed({
  get: () => form.geoMode,
  set: (value: string) => {
    form.geoMode = value as RuntimeSettings["geoMode"];
  },
});

const versionPreview = computed(() => {
  const version = (props.version || "unknown").trim();
  const provider = form.versionProvider.trim();
  const core = `subgate v${version}`;
  return provider ? `${core} provided by ${provider}` : core;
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
    const settings = await api.getSettings();
    commitSettings(settings);
    loaded.value = true;
  } catch (err) {
    const message = err instanceof Error ? err.message : "未知错误";
    loadError.value = message;
    emit("notify", `加载设置失败：${message}`, "err");
  } finally {
    loadingSettings.value = false;
  }
}

function inRange(value: unknown, min: number, max: number): boolean {
  return typeof value === "number" && Number.isInteger(value) && value >= min && value <= max;
}

function settingsProblem(): string | null {
  const f = form;
  if (!inRange(f.rateLimitWindowSec, 1, 3600)) return "IP 频率限制统计时间段需为 1–3600 秒";
  if (!inRange(f.rateLimitMax, 1, 100000)) return "单 IP 最大请求数需为 1–100000 的整数";
  if (!inRange(f.autoBanThreshold, 5, 100000)) return "自动封禁触发次数需为 5–100000 的整数";
  if (!inRange(f.autoBanDurationMin, 1, 31536000)) return "自动封禁时长需为 1–31536000 分钟";
  if (!inRange(f.subIdRateLimitWindowSec, 1, 3600)) return "订阅 ID 限流统计时间段需为 1–3600 秒";
  if (!inRange(f.subIdRateLimitMax, 1, 100000)) return "单订阅 ID 最大请求数需为 1–100000 的整数";
  if (!inRange(f.logRetentionDays, 1, 3650)) return "日志最长保留天数需为 1–3650 的整数";
  if (!inRange(f.logMaxRows, 1000, 10000000)) return "日志最大保留条数需为 1000–10000000 的整数";
  if (f.trustProxy && !f.trustedProxies.trim()) return "开启信任反向代理时至少填写一个可信代理 IP 或网段";
  if (!["online", "local", "auto", "off"].includes(f.geoMode)) return "归属地查询模式无效";
  if (f.geoMode === "local" && !f.geoLocalDbPath.trim()) return "仅本地归属地模式需要填写 MMDB 数据库路径";
  if (!inRange(f.snapshotRetentionDays, 1, 3650)) return "订阅快照最长保留天数需为 1–3650 的整数";
  if (!inRange(f.snapshotMaxCount, 1, 100000)) return "订阅快照最大保留条数需为 1–100000 的整数";
  if (!inRange(f.snapshotMaxTotalMb, 1, 10240)) return "订阅快照总容量上限需为 1–10240 的整数（MB）";
  return null;
}

async function save() {
  if (saving.value || !settingsDirty.value) return;
  const problem = settingsProblem();
  if (problem) {
    emit("notify", problem, "err");
    return;
  }
  saving.value = true;
  try {
    const saved = await api.saveSettings({ ...form });
    commitSettings(saved);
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

onMounted(() => {
  void loadSettings();
  void loadLogStorage();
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
      <nav class="st-anchor-nav" aria-label="设置分组">
        <a class="st-anchor-link" href="#settings-security">访问防护</a>
        <a class="st-anchor-link" href="#settings-version">/version 标识</a>
        <a class="st-anchor-link" href="#settings-geo">IP 归属地</a>
        <a class="st-anchor-link" href="#settings-snapshot">订阅节点快照</a>
        <a class="st-anchor-link" href="#settings-data">日志保留</a>
        <a class="st-anchor-link" href="#settings-converters">转换器</a>
      </nav>
      <form id="settings-form" class="st-settings-grid" @submit.prevent="save">
        <section id="settings-security" class="st-card st-settings-section lg:col-span-2">
          <header class="st-settings-section-head">
            <div class="st-settings-head-main">
              <span class="st-head-icon st-head-icon--blue"><Zap class="h-3.5 w-3.5" /></span>
              <h3>访问防护</h3>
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

            <div class="st-settings-block st-settings-block--divided">
              <div class="flex items-start justify-between gap-4">
                <div>
                  <h4 class="st-settings-block-title">反向代理 IP 透传</h4>
                  <p class="st-settings-block-desc">信任反向代理请求头，记录真实客户端 IP</p>
                </div>
                <div class="flex shrink-0 items-center gap-2.5">
                  <UiSwitch v-model="form.trustProxy" label="信任反向代理请求头" />
                </div>
              </div>
              <div class="mt-4">
                <label class="st-label">可信代理 IP / 网段</label>
                <input
                  v-model="form.trustedProxies"
                  type="text"
                  :disabled="!form.trustProxy"
                  placeholder="127.0.0.1,::1"
                  class="field mono"
                />
                <p class="st-hint">
                  仅当直连来源命中列表时才采用 X-Forwarded-For / X-Real-IP / CF-Connecting-IP；支持 IP 或 CIDR，逗号分隔。建议只填写实际代理的精确 IP（例如 Nginx 容器地址），避免填写整个私网网段导致其他容器伪造客户端 IP；公网直连时请保持关闭。
                </p>
              </div>
            </div>
          </div>
        </section>

        <section id="settings-version" class="st-card st-settings-section lg:col-span-2">
          <header class="st-settings-section-head">
            <div class="st-settings-head-main">
              <span class="st-head-icon st-head-icon--cyan"><Tag class="h-3.5 w-3.5" /></span>
              <h3>公开 /version 标识</h3>
            </div>
          </header>
          <div class="st-settings-section-body">
            <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
              <div>
                <label class="st-label">提供者名称</label>
                <input
                  v-model="form.versionProvider"
                  type="text"
                  maxlength="64"
                  placeholder="例如 mus；留空则不显示 provided by"
                  class="field mono"
                />
                <p class="st-hint">留空时返回默认版本信息</p>
              </div>
              <div class="rounded-field border border-line bg-soft px-3.5 py-3">
                <p class="text-[10.5px] tracking-[0.06em] text-ink-3">当前 /version 返回</p>
                <code class="mono mt-1 block break-all text-[12px] text-ink">{{ versionPreview }}</code>
              </div>
            </div>
          </div>
        </section>

        <section id="settings-geo" class="st-card st-settings-section lg:col-span-2">
          <header class="st-settings-section-head">
            <div class="st-settings-head-main">
              <span class="st-head-icon st-head-icon--blue"><MapPin class="h-3.5 w-3.5" /></span>
              <h3>IP 归属地</h3>
            </div>
          </header>
          <div class="st-settings-section-body">
            <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
              <div>
                <label class="st-label">查询模式</label>
                <UiSelect v-model="geoModeValue" :options="GEO_MODE_OPTIONS" aria-label="IP 归属地查询模式" />
                <p class="st-hint">在线查询会调用第三方接口；本地与关闭模式不会发起外部请求</p>
              </div>
              <div>
                <label class="st-label">本地 MMDB 数据库路径</label>
                <input
                  v-model="form.geoLocalDbPath"
                  type="text"
                  class="field mono"
                  placeholder="/data/GeoLite2-City.mmdb"
                />
                <p class="st-hint">支持 MaxMind GeoIP2 / GeoLite2 City 等 .mmdb（IPv4/IPv6）；仅本地模式必填</p>
              </div>
            </div>
            <div
              class="mt-4 rounded-field border border-line bg-soft px-3 py-2 text-[11px] leading-relaxed text-ink-3"
            >
              模式说明：<strong class="text-ink">在线查询</strong> 优先外部接口；<strong class="text-ink">本地优先</strong>
              命中本地库时离线返回，否则回退在线；<strong class="text-ink">仅本地</strong>
              完全不请求外部接口；<strong class="text-ink">关闭</strong> 仅显示已缓存结果与内网/回环等本地标注。
            </div>
          </div>
        </section>


        <section id="settings-snapshot" class="st-card st-settings-section lg:col-span-2">
          <header class="st-settings-section-head">
            <div class="st-settings-head-main">
              <span class="st-head-icon st-head-icon--green"><Layers class="h-3.5 w-3.5" /></span>
              <h3>订阅节点快照</h3>
            </div>
          </header>
          <div class="st-settings-section-body">
            <div class="flex items-start justify-between gap-4">
              <div>
                <h4 class="st-settings-block-title">保存订阅节点快照</h4>
                <p class="st-settings-block-desc">自动保存可识别的订阅响应原文并解析节点；相同内容自动去重</p>
              </div>
              <div class="flex shrink-0 items-center gap-2.5">
                <UiSwitch v-model="form.snapshotEnabled" label="启用订阅节点快照" />
              </div>
            </div>
            <div class="mt-4 grid grid-cols-1 gap-4 sm:grid-cols-3">
              <div>
                <label class="st-label">最长保留天数</label>
                <input
                  v-model.number="form.snapshotRetentionDays"
                  type="number"
                  min="1"
                  max="3650"
                  :disabled="!form.snapshotEnabled"
                  class="field mono"
                />
                <p class="st-hint">范围 1–3650 天</p>
              </div>
              <div>
                <label class="st-label">最大保留条数</label>
                <input
                  v-model.number="form.snapshotMaxCount"
                  type="number"
                  min="1"
                  max="100000"
                  :disabled="!form.snapshotEnabled"
                  class="field mono"
                />
                <p class="st-hint">超过后优先清理最旧快照</p>
              </div>
              <div>
                <label class="st-label">总容量上限（MB）</label>
                <input
                  v-model.number="form.snapshotMaxTotalMb"
                  type="number"
                  min="1"
                  max="10240"
                  :disabled="!form.snapshotEnabled"
                  class="field mono"
                />
                <p class="st-hint">压缩后存储占用，范围 1–10240 MB</p>
              </div>
            </div>
            <p class="st-hint mt-4">
              原始响应经 gzip 压缩后保存；配置 SUBGATE_SECRET_KEY 时额外使用 AES-256-GCM 加密。单个响应超过 4 MiB 时跳过保存。可在「订阅详情」查看节点并下载原始快照，在「系统 → 存储与数据」查看占用。
            </p>
          </div>
        </section>

        <section id="settings-data" class="st-card st-settings-section lg:col-span-2">
          <header class="st-settings-section-head">
            <div class="st-settings-head-main">
              <span class="st-head-icon st-head-icon--amber"><Database class="h-3.5 w-3.5" /></span>
              <h3>日志保留</h3>
            </div>
          </header>
          <div class="st-settings-section-body">
            <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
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
              <span>数据库占用 <span class="mono text-ink-2">{{ formatBytes(logStorage.databaseBytes) }}</span></span>
              <span>每 {{ formatInterval(logStorage.cleanupIntervalSec) }} 自动清理</span>
              <span v-if="logStorage.expiredLogs + logStorage.overLimitLogs > 0" class="font-medium text-warn">
                待清理 {{ (logStorage.expiredLogs + logStorage.overLimitLogs).toLocaleString() }} 条
              </span>
            </div>
            <p class="st-hint">完整的数据库与缓存占用、分类清理入口位于「系统 → 存储与数据」。</p>
          </div>
        </section>

        <section id="settings-converters" class="st-card st-settings-section lg:col-span-2">
          <header class="st-settings-section-head">
            <div class="st-settings-head-main">
              <span class="st-head-icon st-head-icon--blue"><Layers class="h-3.5 w-3.5" /></span>
              <h3>转换器与 Docker 设置</h3>
            </div>
          </header>
          <div class="st-settings-section-body">
            <p class="st-hint !mt-0">
              内置转换器托管、Adapter 能力路由规则、路由模拟器、Docker API 连接与指标权重建议统一位于「转换器」页面。
            </p>
            <div class="mt-3">
              <UiButton type="button" variant="quiet" size="sm" @click="emit('openConverters')">
                前往转换器与 Docker 设置
              </UiButton>
            </div>
          </div>
        </section>
      </form>
    </template>
  </div>
</template>
