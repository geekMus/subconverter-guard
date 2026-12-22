<script setup lang="ts">
import {
  ChevronDown,
  ClipboardPaste,
  Copy,
  Link2,
  Monitor,
  Moon,
  RefreshCw,
  Scissors,
  SlidersHorizontal,
  Sun,
} from "lucide-vue-next";
import { ElMessage } from "element-plus";
import { computed, nextTick, onMounted, reactive, ref } from "vue";
import type { RemoteConfigGroup } from "../shared/types";
import { copyToClipboard } from "../web/clipboard";
import { getRequestedThemePreference, setThemePreference, themePreference } from "../web/theme";
import PubHelp from "./PubHelp.vue";
import {
  TARGET_OPTIONS,
  buildSubPath,
  createDefaultForm,
  parseSubPath,
  validateConverterForm,
  type ConverterForm,
} from "./converter";

interface PublicConfig {
  brandName: string;
  brandIcon: string;
  shortLink: {
    enabled: boolean;
    defaultTtlDays: number;
    slidingRenewal: boolean;
  };
  remoteConfigs?: RemoteConfigGroup[];
  defaultRemoteConfig?: string;
}

type ToastTone = "ok" | "err";
type ThemeOption = {
  value: "system" | "light" | "dark";
  label: string;
  icon: typeof Monitor;
};

const THEME_OPTIONS: ThemeOption[] = [
  { value: "system", label: "跟随系统", icon: Monitor },
  { value: "light", label: "浅色", icon: Sun },
  { value: "dark", label: "深色", icon: Moon },
];

const ADVANCED_TEXT_FIELDS = [
  "includeRemarks",
  "excludeRemarks",
  "rename",
  "filename",
  "devid",
  "interval",
] as const;
const ADVANCED_FLAG_FIELDS = [
  "nodeList",
  "emoji",
  "insert",
  "udp",
  "xudp",
  "tfo",
  "sort",
  "appendType",
  "tls13",
  "expand",
  "scv",
  "fdn",
  "newName",
  "clashDoh",
  "surgeDoh",
  "singboxIpv6",
] as const;
const DEFAULT_FORM_VALUES = createDefaultForm();

const config = reactive<PublicConfig>({
  brandName: "Subgate",
  brandIcon: "",
  shortLink: { enabled: true, defaultTtlDays: 90, slidingRenewal: true },
});
const form = reactive<ConverterForm>(createDefaultForm());
const remoteConfigGroups = ref<RemoteConfigGroup[]>([]);
const defaultRemoteConfig = ref("");
const errors = reactive<Record<string, string>>({});
const advancedOpen = ref(false);
const serviceVersion = ref("");
const versionProvider = ref("");
const currentYear = new Date().getFullYear();
const longUrl = ref("");
const longPath = ref("");
const shortUrl = ref("");
const shortPath = ref("");
const shortExpiresAt = ref<number | null>(null);
const shortTtlDays = ref<number | null>(null);
const shortError = ref("");
const creatingShort = ref(false);
const sourceRef = ref<{ focus: () => void } | null>(null);
const parseOpen = ref(false);
const parseInput = ref("");
const parseError = ref("");
const parseTextarea = ref<{ focus: () => void } | null>(null);

const origin = window.location.origin;
const brandName = computed(() => config.brandName.trim() || "Subgate");
const currentTheme = computed(
  () => THEME_OPTIONS.find((option) => option.value === themePreference.value) ?? THEME_OPTIONS[0]!,
);
const currentThemeTitle = computed(() => `主题：${currentTheme.value.label}（点击切换）`);
const remoteConfigValue = computed({
  get: () => form.remoteConfig ?? "",
  set: (value: string | undefined | null) => {
    form.remoteConfig = value ?? "";
  },
});
const remoteConfigCustom = computed(() => {
  const value = (form.remoteConfig ?? "").trim();
  if (!value) return "";
  const preset = remoteConfigGroups.value.some((group) =>
    group.options.some((option) => option.value === value),
  );
  return preset ? "" : value;
});
const advancedActiveCount = computed(() => {
  let count = 0;
  for (const key of ADVANCED_TEXT_FIELDS) {
    if (form[key].trim()) count++;
  }
  for (const key of ADVANCED_FLAG_FIELDS) {
    if (form[key] !== DEFAULT_FORM_VALUES[key]) count++;
  }
  return count;
});
const longStale = computed(
  () => Boolean(longPath.value) && longPath.value !== buildSubPath(form),
);
const shortStale = computed(
  () => Boolean(shortPath.value) && shortPath.value !== buildSubPath(form),
);
const shortRenewalHint = computed(() => {
  const days = shortTtlDays.value ?? config.shortLink.defaultTtlDays;
  return config.shortLink.slidingRenewal
    ? `访问后自动顺延 ${days} 天`
    : `固定 ${days} 天，不自动续期`;
});
const outputReady = computed(() => Boolean(longUrl.value || shortUrl.value));

function notify(message: string, tone: ToastTone = "ok") {
  ElMessage({
    message,
    type: tone === "err" ? "error" : "success",
    duration: 2400,
    grouping: true,
    showClose: false,
  });
}

function clearErrors() {
  for (const key of Object.keys(errors)) delete errors[key];
}

function resetResult() {
  longUrl.value = "";
  longPath.value = "";
  shortUrl.value = "";
  shortPath.value = "";
  shortExpiresAt.value = null;
  shortTtlDays.value = null;
  shortError.value = "";
}

function applyForm(next: ConverterForm) {
  clearErrors();
  Object.assign(form, next);
  resetResult();
}

function resetForm() {
  const next = createDefaultForm();
  next.remoteConfig = defaultRemoteConfig.value;
  applyForm(next);
  advancedOpen.value = false;
  notify("已重置转换参数");
}

function ensureValid(): boolean {
  clearErrors();
  const next = validateConverterForm(form);
  Object.assign(errors, next);
  if (Object.keys(next).length > 0) {
    notify("请先修正表单中的必填项", "err");
    if (next.sourceSubUrl) {
      advancedOpen.value = false;
      void nextTick(() => sourceRef.value?.focus());
    }
    if (next.interval) advancedOpen.value = true;
    return false;
  }
  return true;
}

async function copyText(text: string, label: string) {
  if (!text) return;
  try {
    await copyToClipboard(text);
    notify(`已复制${label}`);
  } catch {
    notify("复制失败，请手动选中文本复制", "err");
  }
}

async function generateLong() {
  if (!ensureValid()) return;
  const path = buildSubPath(form);
  longPath.value = path;
  longUrl.value = `${origin}${path}`;
  if (shortPath.value && shortPath.value !== path) {
    shortUrl.value = "";
    shortPath.value = "";
    shortExpiresAt.value = null;
    shortTtlDays.value = null;
  }
  await copyText(longUrl.value, "订阅链接");
}

async function generateShort() {
  if (!config.shortLink.enabled) {
    notify("本站已关闭短链功能", "err");
    return;
  }
  if (!ensureValid()) return;
  creatingShort.value = true;
  shortError.value = "";
  try {
    const path = buildSubPath(form);
    const res = await fetch("/api/public/short-links", {
      method: "POST",
      headers: { "Content-Type": "application/json", Accept: "application/json" },
      body: JSON.stringify({ targetPath: path }),
    });
    const data = (await res.json().catch(() => ({}))) as {
      code?: unknown;
      path?: unknown;
      expiresAt?: unknown;
      ttlDays?: unknown;
      reused?: unknown;
      error?: unknown;
    };
    if (!res.ok) {
      throw new Error(typeof data.error === "string" ? data.error : `短链生成失败（${res.status}）`);
    }
    if (typeof data.path !== "string" || !data.path.startsWith("/d/")) {
      throw new Error("短链生成失败：响应缺少短链地址");
    }
    const reused = data.reused === true;
    longPath.value = path;
    longUrl.value = `${origin}${path}`;
    shortPath.value = path;
    shortUrl.value = `${origin}${data.path}`;
    shortExpiresAt.value = typeof data.expiresAt === "number" ? data.expiresAt : null;
    shortTtlDays.value =
      typeof data.ttlDays === "number" ? data.ttlDays : config.shortLink.defaultTtlDays;
    try {
      await copyToClipboard(shortUrl.value);
      notify(reused ? "已复用现有短链接并复制" : "短链接已生成并复制");
    } catch {
      notify(reused ? "已复用现有短链接，请手动点击复制" : "短链接已生成，请手动点击复制");
    }
  } catch (error) {
    shortError.value = error instanceof Error ? error.message : "短链生成失败，请稍后重试";
    notify(shortError.value, "err");
  } finally {
    creatingShort.value = false;
  }
}

function openParse() {
  parseInput.value = "";
  parseError.value = "";
  parseOpen.value = true;
}

function closeParse() {
  parseOpen.value = false;
}

function confirmParse() {
  try {
    const next = parseSubPath(parseInput.value);
    applyForm(next);
    parseOpen.value = false;
    notify("已解析并回填表单");
  } catch (error) {
    parseError.value = error instanceof Error ? error.message : "链接解析失败";
  }
}

function formatDateTime(ms: number | null): string {
  if (ms === null) return "—";
  return new Intl.DateTimeFormat("zh-CN", {
    year: "numeric",
    month: "2-digit",
    day: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
  }).format(new Date(ms));
}

function cycleTheme(event: MouseEvent) {
  const order = ["system", "light", "dark"] as const;
  const current = getRequestedThemePreference();
  const index = order.indexOf(current);
  const next = order[(index + 1) % order.length]!;
  setThemePreference(next, event);
}

function parseVersionEndpoint(raw: string): { version: string; provider: string } {
  const line = raw.trim().split(/\r?\n/)[0]?.trim() ?? "";
  const match = /^subgate\s+(\S+)(?:\s+provided by\s+(.+))?$/i.exec(line);
  if (match) {
    return { version: match[1] ?? "", provider: (match[2] ?? "").trim() };
  }
  return { version: line, provider: "" };
}

async function loadServiceVersion() {
  try {
    const res = await fetch("/version", {
      headers: { Accept: "text/plain" },
      cache: "no-store",
    });
    if (!res.ok) return;
    const parsed = parseVersionEndpoint(await res.text());
    serviceVersion.value = parsed.version;
    versionProvider.value = parsed.provider;
  } catch {
    // Hide footer metadata when the public version endpoint is unavailable.
  }
}

function applyBrand() {
  const name = config.brandName.trim() || "Subgate";
  document.title = `${name} · 订阅转换`;
  if (config.brandIcon) {
    let link = document.querySelector<HTMLLinkElement>('link[rel="icon"]');
    if (!link) {
      link = document.createElement("link");
      link.rel = "icon";
      document.head.appendChild(link);
    }
    link.href = config.brandIcon;
  }
}

onMounted(async () => {
  void loadServiceVersion();
  try {
    const res = await fetch("/api/public/config", { headers: { Accept: "application/json" } });
    if (res.ok) {
      const data = (await res.json()) as Partial<PublicConfig>;
      if (typeof data.brandName === "string") config.brandName = data.brandName;
      if (typeof data.brandIcon === "string") config.brandIcon = data.brandIcon;
      if (data.shortLink && typeof data.shortLink === "object") {
        if (typeof data.shortLink.enabled === "boolean") {
          config.shortLink.enabled = data.shortLink.enabled;
        }
        if (typeof data.shortLink.defaultTtlDays === "number") {
          config.shortLink.defaultTtlDays = data.shortLink.defaultTtlDays;
        }
        if (typeof data.shortLink.slidingRenewal === "boolean") {
          config.shortLink.slidingRenewal = data.shortLink.slidingRenewal;
        }
      }
      if (Array.isArray(data.remoteConfigs)) {
        remoteConfigGroups.value = data.remoteConfigs
          .filter((group) => group && typeof group.label === "string" && Array.isArray(group.options))
          .map((group) => ({
            label: group.label,
            options: group.options.filter(
              (option) =>
                option &&
                typeof option.label === "string" &&
                typeof option.value === "string" &&
                option.label.trim().length > 0 &&
                option.value.trim().length > 0,
            ),
          }))
          .filter((group) => group.label.trim().length > 0 && group.options.length > 0);
      }
      defaultRemoteConfig.value =
        typeof data.defaultRemoteConfig === "string"
          ? data.defaultRemoteConfig
          : (remoteConfigGroups.value[0]?.options[0]?.value ?? "");
      if (!form.remoteConfig.trim() && defaultRemoteConfig.value) {
        form.remoteConfig = defaultRemoteConfig.value;
      }
    }
  } catch {
    // Fall back to safe defaults when the bootstrap request fails.
  }
  applyBrand();
});
</script>

<template>
  <div class="pub-page">
    <div class="pub-shell">
      <header class="pub-topbar">
        <a class="pub-brand" href="/" aria-label="返回订阅转换首页">
          <span class="pub-brand-mark" aria-hidden="true">
            <img v-if="config.brandIcon" :src="config.brandIcon" alt="" />
            <svg v-else viewBox="0 0 32 32" fill="none">
              <path d="M11 9h8.5a4 4 0 0 1 4 4v4" stroke="currentColor" stroke-width="2.6" stroke-linecap="round" />
              <path d="M21 23h-8.5a4 4 0 0 1-4-4v-4" stroke="currentColor" stroke-width="2.6" stroke-linecap="round" />
            </svg>
          </span>
          <span class="pub-brand-name">{{ brandName }}</span>
        </a>
        <div class="pub-topbar-actions">
          <el-button link class="pub-reset-btn" :icon="RefreshCw" @click="resetForm">重置</el-button>
          <el-button
            class="pub-theme-btn"
            :icon="currentTheme.icon"
            :title="currentThemeTitle"
            :aria-label="currentThemeTitle"
            @click="cycleTheme"
          >
            <span class="pub-theme-label">{{ currentTheme.label }}</span>
          </el-button>
        </div>
      </header>

      <main class="pub-workspace">
        <el-card shadow="never" class="pub-card pub-form-card">
          <div class="pub-card-head">
            <h2>转换参数</h2>
          </div>
          <form class="pub-form" novalidate @submit.prevent="generateLong">
            <div class="pub-field pub-field--source">
              <div class="pub-label-row">
                <label class="pub-label" for="source-url">订阅链接</label>
                <span class="pub-label-hint">每行一个，或使用 <code>|</code> 分隔</span>
              </div>
              <el-input
                id="source-url"
                ref="sourceRef"
                v-model="form.sourceSubUrl"
                type="textarea"
                :rows="3"
                resize="vertical"
                class="pub-source-input"
                :class="{ 'is-invalid': errors.sourceSubUrl }"
                :aria-invalid="Boolean(errors.sourceSubUrl)"
                aria-describedby="source-url-error"
                placeholder="粘贴订阅链接或单节点链接"
                spellcheck="false"
                autocomplete="off"
              />
              <el-text v-if="errors.sourceSubUrl" id="source-url-error" type="danger" size="small" class="pub-error">
                {{ errors.sourceSubUrl }}
              </el-text>
            </div>

            <div class="pub-primary-grid">
              <div class="pub-field">
                <label class="pub-label" for="target-type">生成类型</label>
                <el-select
                  id="target-type"
                  v-model="form.targetKey"
                  class="pub-select"
                  :class="{ 'is-invalid': errors.targetKey }"
                  :aria-invalid="Boolean(errors.targetKey)"
                  placeholder="选择生成类型"
                  popper-class="pub-select-popper pub-select-popper--target"
                >
                  <el-option
                    v-for="option in TARGET_OPTIONS"
                    :key="option.key"
                    :label="option.label"
                    :value="option.key"
                  />
                </el-select>
                <el-text v-if="errors.targetKey" type="danger" size="small" class="pub-error">
                  {{ errors.targetKey }}
                </el-text>
              </div>

              <div class="pub-field">
                <label class="pub-label" for="remote-config">远程配置</label>
                <el-select
                  id="remote-config"
                  v-model="remoteConfigValue"
                  class="pub-select"
                  filterable
                  allow-create
                  default-first-option
                  clearable
                  popper-class="pub-select-popper pub-select-popper--remote"
                  :class="{ 'is-invalid': errors.remoteConfig }"
                  :aria-invalid="Boolean(errors.remoteConfig)"
                  placeholder="选择或输入配置地址"
                >
                  <el-option
                    v-if="remoteConfigCustom"
                    :label="remoteConfigCustom"
                    :value="remoteConfigCustom"
                  />
                  <el-option-group
                    v-for="(group, groupIndex) in remoteConfigGroups"
                    :key="`${groupIndex}-${group.label}`"
                    :label="group.label"
                  >
                    <el-option
                      v-for="(item, optionIndex) in group.options"
                      :key="`${optionIndex}-${item.value}`"
                      :label="item.label"
                      :value="item.value"
                    />
                  </el-option-group>
                </el-select>
              </div>
            </div>

            <div class="pub-advanced-wrap">
              <el-button
                text
                native-type="button"
                class="pub-adv-toggle"
                :aria-expanded="advancedOpen"
                aria-controls="advanced-panel"
                @click="advancedOpen = !advancedOpen"
              >
                <span class="pub-adv-toggle__icon" aria-hidden="true">
                  <SlidersHorizontal />
                </span>
                <span class="pub-adv-toggle__copy">
                  <strong class="pub-adv-toggle__title">高级设置</strong>
                  <small>节点筛选、连接与客户端选项，默认即可</small>
                </span>
                <span class="pub-adv-toggle__action">
                  <span v-if="advancedActiveCount > 0" class="pub-adv-toggle__badge">
                    已调整 {{ advancedActiveCount }} 项
                  </span>
                  <span class="pub-adv-toggle__label">{{ advancedOpen ? "收起" : "展开" }}</span>
                  <ChevronDown
                    class="pub-adv-toggle__chevron"
                    :class="{ 'is-open': advancedOpen }"
                    aria-hidden="true"
                  />
                </span>
              </el-button>

              <el-collapse-transition>
                <div v-show="advancedOpen" id="advanced-panel" class="pub-adv-panel">
                  <div class="pub-adv-groups">
                    <section class="pub-adv-group" aria-labelledby="adv-group-nodes">
                      <header class="pub-adv-group__head">
                        <h2 id="adv-group-nodes">节点与命名</h2>
                        <p>筛选、重命名节点（留空不处理）</p>
                      </header>
                      <div class="pub-adv-fields">
                        <div class="pub-field pub-field--compact">
                          <div class="pub-field-label-row">
                            <label for="include-remarks">包含节点</label>
                            <PubHelp
                              title="包含节点"
                              desc="只保留名称匹配的节点，支持正则表达式；多个关键词用 | 分隔，留空不筛选。"
                              example="香港|日本"
                            />
                          </div>
                          <el-input
                            id="include-remarks"
                            v-model="form.includeRemarks"
                            type="textarea"
                            :rows="1"
                            resize="vertical"
                            class="pub-resizable-line"
                            placeholder="如 香港|日本"
                            autocomplete="off"
                            spellcheck="false"
                            @keydown.enter.prevent
                          />
                        </div>
                        <div class="pub-field pub-field--compact">
                          <div class="pub-field-label-row">
                            <label for="exclude-remarks">排除节点</label>
                            <PubHelp
                              title="排除节点"
                              desc="排除名称匹配的节点，支持正则表达式；多个关键词用 | 分隔，留空不排除。"
                              example="过期|剩余流量|官网"
                            />
                          </div>
                          <el-input
                            id="exclude-remarks"
                            v-model="form.excludeRemarks"
                            type="textarea"
                            :rows="1"
                            resize="vertical"
                            class="pub-resizable-line"
                            placeholder="如 过期|官网"
                            autocomplete="off"
                            spellcheck="false"
                            @keydown.enter.prevent
                          />
                        </div>
                        <div class="pub-field pub-field--compact">
                          <div class="pub-field-label-row">
                            <label for="rename">节点命名</label>
                            <PubHelp
                              title="节点命名"
                              desc="按「原名称@新名称」重命名节点，多条规则用反引号 ` 分隔；留空不处理。"
                              example="香港@香港01`日本@JP"
                            />
                          </div>
                          <el-input
                            id="rename"
                            v-model="form.rename"
                            type="textarea"
                            :rows="1"
                            resize="vertical"
                            class="pub-resizable-line"
                            placeholder="如 香港@香港01"
                            autocomplete="off"
                            spellcheck="false"
                            @keydown.enter.prevent
                          />
                        </div>
                        <div class="pub-field pub-field--compact">
                          <div class="pub-field-label-row">
                            <label for="filename">订阅命名</label>
                            <PubHelp
                              title="订阅命名"
                              desc="自定义保存的订阅文件名（不含路径），留空使用默认文件名。"
                              example="my-sub"
                            />
                          </div>
                          <el-input
                            id="filename"
                            v-model="form.filename"
                            type="textarea"
                            :rows="1"
                            resize="vertical"
                            class="pub-resizable-line"
                            placeholder="如 my-sub"
                            autocomplete="off"
                            spellcheck="false"
                            @keydown.enter.prevent
                          />
                        </div>
                      </div>
                      <div class="pub-option-grid">
                        <div class="pub-option">
                          <el-checkbox v-model="form.nodeList" class="pub-check">仅输出节点信息</el-checkbox>
                          <PubHelp
                            title="仅输出节点信息"
                            desc="只输出节点列表，不包含策略组与分流规则；适合只需要节点文本导入或测速时使用。"
                            example="生成 Clash 节点列表 / 节点 JSON"
                          />
                        </div>
                        <div class="pub-option">
                          <el-checkbox v-model="form.insert" class="pub-check">插入默认节点</el-checkbox>
                          <PubHelp
                            title="插入默认节点"
                            desc="在生成的订阅中插入服务端预设的默认节点（如官网、剩余流量提示）；需要保留这些节点时勾选。"
                            example="保留剩余流量、到期时间提示节点"
                          />
                        </div>
                        <div class="pub-option">
                          <el-checkbox v-model="form.sort" class="pub-check">基础节点排序</el-checkbox>
                          <PubHelp
                            title="基础节点排序"
                            desc="对输出的节点或策略组按名称再次排序；适合想让节点按名称或地区统一排列时勾选。"
                            example="节点按字母或地区顺序排列"
                          />
                        </div>
                        <div class="pub-option">
                          <el-checkbox v-model="form.fdn" class="pub-check">过滤不支持节点</el-checkbox>
                          <PubHelp
                            title="过滤不支持节点"
                            desc="过滤当前目标客户端不支持的节点；如果转换后出现不兼容节点导致导入失败，可以勾选。"
                            example="Surge 转换时剔除不支持的协议节点"
                          />
                        </div>
                      </div>
                    </section>

                    <section class="pub-adv-group" aria-labelledby="adv-group-connection">
                      <header class="pub-adv-group__head">
                        <h2 id="adv-group-connection">连接与订阅</h2>
                        <p>协议开关与更新、设备信息</p>
                      </header>
                      <div class="pub-option-grid">
                        <div class="pub-option">
                          <el-checkbox v-model="form.udp" class="pub-check">启用 UDP</el-checkbox>
                          <PubHelp
                            title="启用 UDP"
                            desc="允许节点转发 UDP 流量；客户端与服务端都支持时再勾选，常用于游戏或语音。"
                            example="香港节点开启 UDP 用于游戏"
                          />
                        </div>
                        <div class="pub-option">
                          <el-checkbox v-model="form.xudp" class="pub-check">启用 XUDP</el-checkbox>
                          <PubHelp
                            title="启用 XUDP"
                            desc="为 VLESS / VMess 等协议启用 XUDP 复用；UDP 无法直连或丢包时可尝试勾选。"
                            example="VLESS 节点 UDP 游戏 / 语音"
                          />
                        </div>
                        <div class="pub-option">
                          <el-checkbox v-model="form.tfo" class="pub-check">启用 TFO</el-checkbox>
                          <PubHelp
                            title="启用 TFO"
                            desc="开启 TCP Fast Open 以降低建连延迟；需要服务端与网络同时支持，否则保持关闭。"
                            example="服务端支持 TFO 时勾选"
                          />
                        </div>
                        <div class="pub-option">
                          <el-checkbox v-model="form.tls13" class="pub-check">开启 TLS 1.3</el-checkbox>
                          <PubHelp
                            title="开启 TLS 1.3"
                            desc="为支持的节点写入 TLS 1.3 参数；客户端与服务端都支持 TLS 1.3 时勾选。"
                            example="节点支持 TLS 1.3 时勾选"
                          />
                        </div>
                        <div class="pub-option">
                          <el-checkbox v-model="form.scv" class="pub-check">跳过证书验证</el-checkbox>
                          <PubHelp
                            title="跳过证书验证"
                            desc="跳过 TLS 证书校验；仅在节点使用自签名证书且无法连接时勾选，存在安全风险。"
                            example="自签名证书节点连接失败时尝试"
                          />
                        </div>
                      </div>
                      <div class="pub-adv-fields">
                        <div class="pub-field pub-field--compact">
                          <div class="pub-field-label-row">
                            <label for="interval">更新间隔 <span class="pub-label-hint">（天）</span></label>
                            <PubHelp
                              title="更新间隔（天）"
                              desc="写入订阅的自动更新间隔天数，留空不写入；需填写 1–3650 的整数。"
                              example="1（每天更新）"
                            />
                          </div>
                          <el-input
                            id="interval"
                            v-model="form.interval"
                            type="textarea"
                            :rows="1"
                            resize="vertical"
                            class="pub-resizable-line"
                            inputmode="numeric"
                            :class="{ 'is-invalid': errors.interval }"
                            :aria-invalid="Boolean(errors.interval)"
                            placeholder="如 1 或 7"
                            autocomplete="off"
                            spellcheck="false"
                            @keydown.enter.prevent
                          />
                          <el-text v-if="errors.interval" type="danger" size="small" class="pub-error">
                            {{ errors.interval }}
                          </el-text>
                        </div>
                        <div class="pub-field pub-field--compact">
                          <div class="pub-field-label-row">
                            <label for="devid">远程设备</label>
                            <PubHelp
                              title="远程设备"
                              desc="仅 Quantumult X 远程资源使用：填写对应的设备 ID；其他客户端留空。"
                              example="A1B2C3D4E5F6"
                            />
                          </div>
                          <el-input
                            id="devid"
                            v-model="form.devid"
                            type="textarea"
                            :rows="1"
                            resize="vertical"
                            class="pub-resizable-line"
                            placeholder="如 A1B2C3D4E5F6"
                            autocomplete="off"
                            spellcheck="false"
                            @keydown.enter.prevent
                          />
                        </div>
                      </div>
                    </section>

                    <section class="pub-adv-group" aria-labelledby="adv-group-client">
                      <header class="pub-adv-group__head">
                        <h2 id="adv-group-client">客户端兼容</h2>
                        <p>按所用客户端调整，默认即可</p>
                      </header>
                      <div class="pub-option-grid">
                        <div class="pub-option">
                          <el-checkbox v-model="form.emoji" class="pub-check">Emoji</el-checkbox>
                          <PubHelp
                            title="Emoji"
                            desc="在节点名称前自动添加地区或国旗 Emoji，便于在客户端中快速辨认节点地区。"
                            example="香港节点显示为 🇭🇰 香港"
                          />
                        </div>
                        <div class="pub-option">
                          <el-checkbox v-model="form.expand" class="pub-check">展开规则全文</el-checkbox>
                          <PubHelp
                            title="展开规则全文"
                            desc="将远程规则集展开为规则全文写入订阅；如果配置过大，或客户端支持 rule-provider，可关闭。"
                            example="Clash 使用 rule-provider 时可关闭"
                          />
                        </div>
                        <div class="pub-option">
                          <el-checkbox v-model="form.appendType" class="pub-check">插入节点类型</el-checkbox>
                          <PubHelp
                            title="插入节点类型"
                            desc="在节点名称后附加协议类型标记，方便在客户端里区分不同协议的节点。"
                            example="香港节点显示为 香港 [SS]"
                          />
                        </div>
                        <div class="pub-option">
                          <el-checkbox v-model="form.newName" class="pub-check">Clash 新字段名</el-checkbox>
                          <PubHelp
                            title="Clash 新字段名"
                            desc="使用新版 Clash 字段 / 组名（proxies、proxy-groups、rules）；Mihomo / Clash Verge 等新客户端保持开启，旧客户端不兼容时关闭。"
                            example="Mihomo / Clash Verge Rev 保持开启"
                          />
                        </div>
                        <div class="pub-option">
                          <el-checkbox v-model="form.clashDoh" class="pub-check">Clash.DoH</el-checkbox>
                          <PubHelp
                            title="Clash.DoH"
                            desc="为 Clash 配置写入 DoH DNS 设置；仅当目标为 Clash 且客户端支持 DoH 时勾选。"
                            example="Clash 启用 DoH 解析时勾选"
                          />
                        </div>
                        <div class="pub-option">
                          <el-checkbox v-model="form.surgeDoh" class="pub-check">Surge.DoH</el-checkbox>
                          <PubHelp
                            title="Surge.DoH"
                            desc="为 Surge 配置写入 DoH DNS 设置；仅当目标为 Surge 时生效。"
                            example="Surge 配置使用 DoH 时勾选"
                          />
                        </div>
                        <div class="pub-option">
                          <el-checkbox v-model="form.singboxIpv6" class="pub-check">Sing-Box IPv6</el-checkbox>
                          <PubHelp
                            title="Sing-Box IPv6"
                            desc="允许 Sing-Box 使用 IPv6 解析并连接节点；仅当目标为 Sing-Box 且节点 / 网络支持 IPv6 时勾选。"
                            example="Sing-Box 节点含 IPv6 地址时勾选"
                          />
                        </div>
                      </div>
                    </section>
                  </div>
                </div>
              </el-collapse-transition>
            </div>

            <div class="pub-actions">
              <el-button type="primary" native-type="submit" class="pub-main-btn pub-main-btn--primary" :icon="Link2">
                生成订阅链接
              </el-button>
              <el-button
                class="pub-main-btn pub-main-btn--secondary"
                :icon="Scissors"
                :loading="creatingShort"
                :disabled="!config.shortLink.enabled"
                @click="generateShort"
              >
                {{ creatingShort ? "生成中..." : "生成短链接" }}
              </el-button>
              <el-button class="pub-main-btn pub-main-btn--ghost" :icon="ClipboardPaste" @click="openParse">
                从URL解析
              </el-button>
            </div>

            <el-alert
              v-if="!config.shortLink.enabled"
              class="pub-note"
              type="warning"
              :closable="false"
              show-icon
              title="本站已关闭短链功能"
            />
            <el-text v-if="shortError" type="danger" size="small" class="pub-error">{{ shortError }}</el-text>
          </form>
        </el-card>

        <aside class="pub-sidebar">
          <el-card shadow="never" class="pub-card pub-result-card pub-output">
            <div class="pub-card-head pub-result-head">
              <h2>转换结果</h2>
              <span class="pub-result-state" :class="{ 'is-ready': outputReady }">
                <span class="pub-result-state__dot" aria-hidden="true" />
                {{ outputReady ? "已生成" : "等待生成" }}
              </span>
            </div>
            <div class="pub-output__grid">
              <div class="pub-output__item">
                <div class="pub-output__head">
                  <label class="pub-output__label" for="custom-sub-url">订阅链接</label>
                </div>
                <div class="pub-output__control">
                  <el-input
                    id="custom-sub-url"
                    class="pub-output__input"
                    type="textarea"
                    :rows="1"
                    resize="vertical"
                    :model-value="longUrl"
                    readonly
                    placeholder="生成后显示"
                    aria-label="订阅链接"
                    spellcheck="false"
                  />
                  <el-button
                    class="pub-copy-btn"
                    :icon="Copy"
                    :disabled="!longUrl"
                    @click="copyText(longUrl, '订阅链接')"
                  >
                    复制
                  </el-button>
                </div>
                <el-text v-if="longStale" type="warning" size="small" class="pub-warn">
                  表单已修改，请重新生成。
                </el-text>
              </div>

              <div class="pub-output__item">
                <div class="pub-output__head">
                  <label class="pub-output__label" for="custom-short-url">订阅短链</label>
                </div>
                <div class="pub-output__control">
                  <el-input
                    id="custom-short-url"
                    class="pub-output__input"
                    type="textarea"
                    :rows="1"
                    resize="vertical"
                    :model-value="shortUrl"
                    readonly
                    :placeholder="config.shortLink.enabled ? '生成后显示' : '短链功能已关闭'"
                    aria-label="订阅短链"
                    spellcheck="false"
                  />
                  <el-button
                    class="pub-copy-btn"
                    :icon="Copy"
                    :disabled="!shortUrl"
                    @click="copyText(shortUrl, '短链接')"
                  >
                    复制
                  </el-button>
                </div>
                <el-text v-if="shortUrl && shortExpiresAt" type="info" size="small" class="pub-output__meta">
                  {{ formatDateTime(shortExpiresAt) }} 到期 · {{ shortRenewalHint }}
                </el-text>
                <el-text v-if="shortStale" type="warning" size="small" class="pub-warn">
                  表单已修改，短链仍指向生成时的参数。
                </el-text>
              </div>
            </div>
          </el-card>
        </aside>
      </main>

      <footer v-if="versionProvider || serviceVersion" class="pub-footer" aria-label="站点信息">
        <span v-if="versionProvider" class="pub-footer__copyright">© {{ currentYear }} {{ versionProvider }}</span>
        <span v-if="versionProvider && serviceVersion" class="pub-footer__sep" aria-hidden="true">·</span>
        <span v-if="serviceVersion" class="pub-footer__version">{{ serviceVersion }}</span>
      </footer>
    </div>

    <el-dialog
      v-model="parseOpen"
      class="pub-dialog"
      width="560px"
      align-center
      title="从URL解析"
      @opened="parseTextarea?.focus()"
    >
      <p class="pub-dialog-desc">
        可以从生成的长链接中解析信息，填入页面中去。
      </p>
      <label class="pub-field-label" for="parse-input">转换链接</label>
      <el-input
        id="parse-input"
        ref="parseTextarea"
        v-model="parseInput"
        type="textarea"
        :rows="7"
        resize="vertical"
        class="pub-mono"
        placeholder="https://sub.example.com/sub?target=clash&url=..."
        spellcheck="false"
        autocomplete="off"
      />
      <el-text v-if="parseError" type="danger" size="small" class="pub-error" role="alert">
        {{ parseError }}
      </el-text>
      <el-text type="info" size="small" class="pub-hint">
        不会解析 <code>/d/&lt;code&gt;</code> 短链，避免暴露原始订阅地址。
      </el-text>
      <template #footer>
        <el-button @click="closeParse()">取消</el-button>
        <el-button
          type="primary"
          :icon="ClipboardPaste"
          :disabled="!parseInput.trim()"
          @click="confirmParse"
        >
          解析并回填
        </el-button>
      </template>
    </el-dialog>
  </div>
</template>
