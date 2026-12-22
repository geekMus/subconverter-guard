<script setup lang="ts">
import {
  Check,
  ChevronDown,
  ClipboardPaste,
  Copy,
  Link2,
  LoaderCircle,
  Monitor,
  Moon,
  RefreshCw,
  Scissors,
  ShieldCheck,
  SlidersHorizontal,
  Sun,
  X,
} from "lucide-vue-next";
import { computed, nextTick, onBeforeUnmount, onMounted, reactive, ref } from "vue";
import { copyToClipboard } from "../web/clipboard";
import { getRequestedThemePreference, setThemePreference, themePreference } from "../web/theme";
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

const config = reactive<PublicConfig>({
  brandName: "Subgate",
  brandIcon: "",
  shortLink: { enabled: true, defaultTtlDays: 90, slidingRenewal: true },
});
const configLoaded = ref(false);
const form = reactive<ConverterForm>(createDefaultForm());
const errors = reactive<Record<string, string>>({});
const advancedOpen = ref(false);
const longUrl = ref("");
const longPath = ref("");
const shortUrl = ref("");
const shortPath = ref("");
const shortExpiresAt = ref<number | null>(null);
const shortTtlDays = ref<number | null>(null);
const shortError = ref("");
const creatingShort = ref(false);
const sourceRef = ref<HTMLTextAreaElement | null>(null);
const parseOpen = ref(false);
const parseInput = ref("");
const parseError = ref("");
const parseTextarea = ref<HTMLTextAreaElement | null>(null);
let parseReturnFocus: HTMLElement | null = null;
const toast = reactive<{ visible: boolean; message: string; tone: ToastTone }>({
  visible: false,
  message: "",
  tone: "ok",
});
let toastTimer: number | undefined;

const origin = window.location.origin;
const brandName = computed(() => config.brandName.trim() || "Subgate");
const currentTheme = computed(
  () => THEME_OPTIONS.find((option) => option.value === themePreference.value) ?? THEME_OPTIONS[0]!,
);
const currentThemeTitle = computed(() => `主题：${currentTheme.value.label}（点击切换）`);
const longStale = computed(
  () => Boolean(longPath.value) && longPath.value !== buildSubPath(form),
);
const shortStale = computed(
  () => Boolean(shortPath.value) && shortPath.value !== buildSubPath(form),
);
const shortRenewalHint = computed(() => {
  const days = shortTtlDays.value ?? config.shortLink.defaultTtlDays;
  return config.shortLink.slidingRenewal
    ? `有效访问会自动顺延为当前时间起 ${days} 天`
    : `固定有效期 ${days} 天，不自动续期`;
});

function notify(message: string, tone: ToastTone = "ok") {
  toast.message = message;
  toast.tone = tone;
  toast.visible = true;
  if (toastTimer !== undefined) window.clearTimeout(toastTimer);
  toastTimer = window.setTimeout(() => {
    toast.visible = false;
  }, 3400);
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
  applyForm(createDefaultForm());
  advancedOpen.value = false;
  notify("已重置转换参数");
}

function ensureValid(): boolean {
  clearErrors();
  const next = validateConverterForm(form);
  Object.assign(errors, next);
  if (Object.keys(next).length > 0) {
    notify("请先修正表单中的必填项", "err");
    if (next.sourceSubUrl) void nextTick(() => sourceRef.value?.focus());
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
      error?: unknown;
    };
    if (!res.ok) {
      throw new Error(typeof data.error === "string" ? data.error : `短链生成失败（${res.status}）`);
    }
    if (typeof data.path !== "string" || !data.path.startsWith("/d/")) {
      throw new Error("短链生成失败：响应缺少短链地址");
    }
    longPath.value = path;
    longUrl.value = `${origin}${path}`;
    shortPath.value = path;
    shortUrl.value = `${origin}${data.path}`;
    shortExpiresAt.value = typeof data.expiresAt === "number" ? data.expiresAt : null;
    shortTtlDays.value =
      typeof data.ttlDays === "number" ? data.ttlDays : config.shortLink.defaultTtlDays;
    try {
      await copyToClipboard(shortUrl.value);
      notify("短链接已生成并复制");
    } catch {
      notify("短链接已生成，请手动点击复制");
    }
  } catch (error) {
    shortError.value = error instanceof Error ? error.message : "短链生成失败，请稍后重试";
    notify(shortError.value, "err");
  } finally {
    creatingShort.value = false;
  }
}

function openParse() {
  parseReturnFocus = document.activeElement instanceof HTMLElement ? document.activeElement : null;
  parseInput.value = "";
  parseError.value = "";
  parseOpen.value = true;
  void nextTick(() => parseTextarea.value?.focus());
}

function closeParse(restoreFocus = true) {
  parseOpen.value = false;
  if (restoreFocus) {
    void nextTick(() => parseReturnFocus?.focus());
  }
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

function onKeydown(event: KeyboardEvent) {
  if (event.key === "Escape" && parseOpen.value) {
    event.preventDefault();
    closeParse();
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
  window.addEventListener("keydown", onKeydown);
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
    }
  } catch {
    // Fall back to safe defaults when the bootstrap request fails.
  }
  configLoaded.value = true;
  applyBrand();
});

onBeforeUnmount(() => {
  window.removeEventListener("keydown", onKeydown);
  if (toastTimer !== undefined) window.clearTimeout(toastTimer);
});
</script>

<template>
  <div class="pub-shell">
    <header class="pub-header">
      <a class="pub-brand" href="/" aria-label="返回订阅转换首页">
        <span class="pub-brand-mark" aria-hidden="true">
          <img v-if="config.brandIcon" :src="config.brandIcon" alt="" />
          <svg v-else viewBox="0 0 32 32" fill="none">
            <path d="M11 9h8.5a4 4 0 0 1 4 4v4" stroke="currentColor" stroke-width="2.6" stroke-linecap="round" />
            <path d="M21 23h-8.5a4 4 0 0 1-4-4v-4" stroke="currentColor" stroke-width="2.6" stroke-linecap="round" />
          </svg>
        </span>
        <span class="pub-brand-copy">
          <strong>{{ brandName }}</strong>
          <span>订阅转换</span>
        </span>
      </a>
      <button
        class="pub-theme-btn"
        type="button"
        :title="currentThemeTitle"
        :aria-label="currentThemeTitle"
        @click="cycleTheme"
      >
        <component :is="currentTheme.icon" :size="17" :stroke-width="1.8" aria-hidden="true" />
        <span>{{ currentTheme.label }}</span>
      </button>
    </header>

    <main class="pub-main">
      <section class="pub-hero">
        <div class="pub-eyebrow">
          <ShieldCheck :size="15" aria-hidden="true" />
          <span>本站转换服务</span>
        </div>
        <h1>在线订阅转换</h1>
        <p>
          粘贴订阅链接并选择客户端生成类型，生成长链接或本站短链。请求固定使用本站
          <code>/sub</code> 与 <code>/d/</code> 服务，不提供后端切换。
        </p>
        <div class="pub-hero-meta">
          <span class="pub-chip">固定入口 <code>/sub</code></span>
          <span class="pub-chip">本站短链 <code>/d/&lt;code&gt;</code></span>
          <span class="pub-chip">{{ config.shortLink.slidingRenewal ? "访问自动续期" : "固定有效期" }}</span>
        </div>
      </section>

      <div class="pub-grid">
        <section class="pub-card pub-form-card" aria-labelledby="form-title">
          <header class="pub-card-head">
            <div class="pub-card-title">
              <span class="pub-step">01</span>
              <h2 id="form-title">配置转换参数</h2>
            </div>
            <button class="pub-text-btn" type="button" @click="resetForm">
              <RefreshCw :size="14" aria-hidden="true" /> 重置
            </button>
          </header>

          <form class="pub-form" novalidate @submit.prevent="generateLong">
            <div class="pub-field">
              <div class="pub-label-row">
                <label for="source-url">订阅链接 <span class="pub-required">必填</span></label>
                <span class="pub-label-hint">多个链接每行一个，也支持 <code>|</code> 分隔</span>
              </div>
              <textarea
                id="source-url"
                ref="sourceRef"
                v-model="form.sourceSubUrl"
                rows="4"
                :class="{ 'is-invalid': errors.sourceSubUrl }"
                :aria-invalid="Boolean(errors.sourceSubUrl)"
                aria-describedby="source-url-error"
                placeholder="https://example.com/subscription"
                spellcheck="false"
                autocomplete="off"
              ></textarea>
              <p v-if="errors.sourceSubUrl" id="source-url-error" class="pub-error">
                {{ errors.sourceSubUrl }}
              </p>
            </div>

            <div class="pub-field-grid">
              <div class="pub-field">
                <label for="target-type">生成类型 <span class="pub-required">必填</span></label>
                <div class="pub-select-wrap">
                  <select
                    id="target-type"
                    v-model="form.targetKey"
                    :class="{ 'is-invalid': errors.targetKey }"
                    :aria-invalid="Boolean(errors.targetKey)"
                  >
                    <option v-for="option in TARGET_OPTIONS" :key="option.key" :value="option.key">
                      {{ option.label }}
                    </option>
                  </select>
                  <ChevronDown :size="16" aria-hidden="true" />
                </div>
                <p v-if="errors.targetKey" class="pub-error">{{ errors.targetKey }}</p>
              </div>

              <div class="pub-field">
                <div class="pub-label-row">
                  <label for="remote-config">远程配置</label>
                  <span class="pub-label-hint">可选</span>
                </div>
                <input
                  id="remote-config"
                  v-model="form.remoteConfig"
                  type="url"
                  inputmode="url"
                  placeholder="https://example.com/config.ini"
                  autocomplete="off"
                  spellcheck="false"
                />
                <p class="pub-hint">仅填写你信任的配置地址，本站不内置第三方配置清单。</p>
              </div>
            </div>

            <div class="pub-accordion">
              <button
                type="button"
                class="pub-accordion-trigger"
                :aria-expanded="advancedOpen"
                aria-controls="advanced-panel"
                @click="advancedOpen = !advancedOpen"
              >
                <span class="pub-accordion-label">
                  <SlidersHorizontal :size="16" aria-hidden="true" />
                  高级设置
                  <span class="pub-accordion-count">节点筛选 · 重命名 · 更新间隔 · 客户端选项</span>
                </span>
                <span class="pub-accordion-icon" :class="{ 'is-open': advancedOpen }">
                  <ChevronDown :size="16" aria-hidden="true" />
                </span>
              </button>
              <div v-show="advancedOpen" id="advanced-panel" class="pub-accordion-panel">
                <div class="pub-field-grid pub-field-grid--three">
                  <div class="pub-field">
                    <label for="include-remarks">包含节点</label>
                    <input id="include-remarks" v-model="form.includeRemarks" type="text" placeholder="要保留的节点，支持正则" autocomplete="off" />
                  </div>
                  <div class="pub-field">
                    <label for="exclude-remarks">排除节点</label>
                    <input id="exclude-remarks" v-model="form.excludeRemarks" type="text" placeholder="要排除的节点，支持正则" autocomplete="off" />
                  </div>
                  <div class="pub-field">
                    <label for="rename">节点命名</label>
                    <input id="rename" v-model="form.rename" type="text" placeholder="例如 a@b`1@2" autocomplete="off" />
                  </div>
                  <div class="pub-field">
                    <label for="devid">远程设备 ID</label>
                    <input id="devid" v-model="form.devid" type="text" placeholder="Quantumult X 远程设备 ID" autocomplete="off" />
                  </div>
                  <div class="pub-field">
                    <label for="interval">更新间隔 <span class="pub-label-hint">（天）</span></label>
                    <input
                      id="interval"
                      v-model="form.interval"
                      type="text"
                      inputmode="numeric"
                      :class="{ 'is-invalid': errors.interval }"
                      :aria-invalid="Boolean(errors.interval)"
                      placeholder="例如 24"
                      autocomplete="off"
                    />
                    <p v-if="errors.interval" class="pub-error">{{ errors.interval }}</p>
                  </div>
                  <div class="pub-field">
                    <label for="filename">订阅命名</label>
                    <input id="filename" v-model="form.filename" type="text" placeholder="客户端显示的文件名" autocomplete="off" />
                  </div>
                </div>

                <fieldset class="pub-checks">
                  <legend>通用选项</legend>
                  <div class="pub-check-grid">
                    <label class="pub-check"><input v-model="form.emoji" type="checkbox" /><span>Emoji</span></label>
                    <label class="pub-check"><input v-model="form.nodeList" type="checkbox" /><span>仅输出节点信息</span></label>
                    <label class="pub-check"><input v-model="form.udp" type="checkbox" /><span>启用 UDP</span></label>
                    <label class="pub-check"><input v-model="form.xudp" type="checkbox" /><span>启用 XUDP</span></label>
                    <label class="pub-check"><input v-model="form.tfo" type="checkbox" /><span>启用 TFO</span></label>
                    <label class="pub-check"><input v-model="form.sort" type="checkbox" /><span>基础节点排序</span></label>
                    <label class="pub-check"><input v-model="form.expand" type="checkbox" /><span>展开规则全文</span></label>
                    <label class="pub-check"><input v-model="form.appendType" type="checkbox" /><span>插入节点类型</span></label>
                    <label class="pub-check"><input v-model="form.tls13" type="checkbox" /><span>开启 TLS 1.3</span></label>
                    <label class="pub-check"><input v-model="form.scv" type="checkbox" /><span>跳过证书验证</span></label>
                    <label class="pub-check"><input v-model="form.fdn" type="checkbox" /><span>过滤不支持节点</span></label>
                  </div>
                </fieldset>

                <fieldset class="pub-checks">
                  <legend>客户端专项</legend>
                  <div class="pub-check-grid">
                    <label class="pub-check"><input v-model="form.newName" type="checkbox" /><span>Clash 新字段名</span></label>
                    <label class="pub-check"><input v-model="form.clashDoh" type="checkbox" /><span>Clash.DoH</span></label>
                    <label class="pub-check"><input v-model="form.surgeDoh" type="checkbox" /><span>Surge.DoH</span></label>
                    <label class="pub-check"><input v-model="form.singboxIpv6" type="checkbox" /><span>Sing-Box 支持 IPv6</span></label>
                  </div>
                </fieldset>
              </div>
            </div>

            <div class="pub-actions">
              <button type="submit" class="pub-btn pub-btn--primary">
                <Link2 :size="17" aria-hidden="true" />
                生成订阅链接
              </button>
              <button
                type="button"
                class="pub-btn pub-btn--secondary"
                :disabled="creatingShort || !config.shortLink.enabled"
                @click="generateShort"
              >
                <LoaderCircle v-if="creatingShort" class="pub-spin" :size="17" aria-hidden="true" />
                <Scissors v-else :size="17" aria-hidden="true" />
                {{ creatingShort ? "生成中..." : "生成短链接" }}
              </button>
              <button type="button" class="pub-btn pub-btn--ghost" @click="openParse">
                <ClipboardPaste :size="17" aria-hidden="true" />
                解析已有链接
              </button>
            </div>
            <p v-if="!config.shortLink.enabled && configLoaded" class="pub-notice">
              本站已关闭短链功能，仍可生成并复制订阅链接。
            </p>
            <p v-if="shortError" class="pub-error">{{ shortError }}</p>
            <p class="pub-form-note">
              <ShieldCheck :size="14" aria-hidden="true" />
              <span>
                长链接固定使用当前站点 <code>/sub</code>；短链由本站 <code>/d/&lt;code&gt;</code>
                提供并复用现有防护、缓存与请求日志。
              </span>
            </p>
          </form>
        </section>

        <aside class="pub-side">
          <section class="pub-card pub-result-card" aria-labelledby="result-title">
            <header class="pub-card-head">
              <div class="pub-card-title">
                <span class="pub-step">02</span>
                <h2 id="result-title">转换结果</h2>
              </div>
              <span class="pub-status-pill" :class="{ 'is-ready': Boolean(longUrl || shortUrl) }">
                {{ longUrl || shortUrl ? "已生成" : "等待生成" }}
              </span>
            </header>

            <div v-if="!longUrl && !shortUrl" class="pub-empty">
              <div class="pub-empty-icon" aria-hidden="true">
                <Link2 :size="22" />
              </div>
              <p>填写订阅信息后点击「生成订阅链接」或「生成短链接」，结果会显示在这里。</p>
            </div>

            <template v-else>
              <div class="pub-result-block">
                <div class="pub-result-head">
                  <span>订阅链接</span>
                  <button
                    type="button"
                    class="pub-text-btn"
                    :disabled="!longUrl"
                    @click="copyText(longUrl, '订阅链接')"
                  >
                    <Copy :size="14" aria-hidden="true" /> 复制
                  </button>
                </div>
                <div class="pub-result-code">{{ longUrl || "尚未生成，请点击「生成订阅链接」" }}</div>
                <p v-if="longStale" class="pub-warn">表单已变更，请重新生成订阅链接。</p>
              </div>

              <div class="pub-result-block pub-result-block--short">
                <div class="pub-result-head">
                  <span>订阅短链</span>
                  <button
                    type="button"
                    class="pub-text-btn"
                    :disabled="!shortUrl"
                    @click="copyText(shortUrl, '短链接')"
                  >
                    <Copy :size="14" aria-hidden="true" /> 复制
                  </button>
                </div>
                <div v-if="shortUrl" class="pub-result-code pub-result-code--short">{{ shortUrl }}</div>
                <div v-else-if="config.shortLink.enabled" class="pub-result-placeholder">
                  点击「生成短链接」后显示，本站不调用任何外部短链服务。
                </div>
                <div v-else class="pub-result-placeholder">短链功能已由管理员关闭。</div>
                <p v-if="shortUrl && shortExpiresAt" class="pub-hint">
                  有效期至 {{ formatDateTime(shortExpiresAt) }} · {{ shortRenewalHint }}
                </p>
                <p v-if="shortStale" class="pub-warn">
                  表单已变更，当前短链仍指向生成时的参数；如需更新请重新生成。
                </p>
              </div>

              <button
                v-if="shortUrl && config.shortLink.enabled"
                type="button"
                class="pub-btn pub-btn--secondary pub-btn--block"
                :disabled="creatingShort"
                @click="generateShort"
              >
                <RefreshCw :size="16" :class="{ 'pub-spin': creatingShort }" aria-hidden="true" />
                为当前表单重新生成短链
              </button>
            </template>
          </section>

          <section class="pub-card pub-help-card" aria-labelledby="help-title">
            <header class="pub-card-head">
              <div class="pub-card-title">
                <span class="pub-step">03</span>
                <h2 id="help-title">使用说明</h2>
              </div>
            </header>
            <ol class="pub-help-list">
              <li>填写订阅链接并选择客户端生成类型。</li>
              <li>生成订阅链接后会显示并尝试复制，可直接粘贴到客户端使用。</li>
              <li>
                短链默认有效 <strong>{{ config.shortLink.defaultTtlDays }} 天</strong>
                <template v-if="config.shortLink.slidingRenewal">
                  ，每次有效访问会自动顺延为当前时间起 {{ config.shortLink.defaultTtlDays }} 天。
                </template>
                <template v-else>，不自动续期。</template>
              </li>
              <li>
                访问短链 <code>/d/&lt;code&gt;</code> 会直接进入本站转换与防护流程，请求日志同时记录短码和对应完整链接。
              </li>
            </ol>
            <details class="pub-details">
              <summary>手动拼接 /sub 接口</summary>
              <p>也可以直接拼接订阅地址：</p>
              <code class="pub-inline-code">{{ origin }}/sub?target=clash&amp;url=https%3A%2F%2Fexample.com%2Fsub</code>
              <p class="pub-hint">
                <code>target</code> 为生成类型，<code>url</code> 为 URL 编码后的订阅地址，多个地址用
                <code>|</code> 分隔。
              </p>
            </details>
          </section>

          <p class="pub-foot">{{ brandName }} · 本站订阅转换与短链服务</p>
        </aside>
      </div>
    </main>

    <Transition name="pub-toast">
      <div
        v-if="toast.visible"
        class="pub-toast"
        :class="toast.tone === 'err' ? 'is-err' : 'is-ok'"
        role="status"
        aria-live="polite"
      >
        <component :is="toast.tone === 'err' ? X : Check" :size="16" aria-hidden="true" />
        <span>{{ toast.message }}</span>
      </div>
    </Transition>

    <div v-if="parseOpen" class="pub-modal-backdrop" @click.self="closeParse()">
      <section class="pub-modal" role="dialog" aria-modal="true" aria-labelledby="parse-title">
        <header class="pub-modal-head">
          <div class="pub-card-title">
            <span class="pub-step">URL</span>
            <h2 id="parse-title">解析已有链接</h2>
          </div>
          <button class="pub-icon-btn" type="button" aria-label="关闭解析弹窗" @click="closeParse()">
            <X :size="18" aria-hidden="true" />
          </button>
        </header>
        <p class="pub-modal-desc">
          粘贴完整的 <code>/sub?...</code> 转换链接，解析后自动回填表单。解析在浏览器本地完成，不请求外部地址。
        </p>
        <label class="pub-label" for="parse-input">转换链接</label>
        <textarea
          id="parse-input"
          ref="parseTextarea"
          v-model="parseInput"
          class="pub-mono"
          rows="7"
          placeholder="https://sub.example.com/sub?target=clash&url=..."
          spellcheck="false"
          autocomplete="off"
        ></textarea>
        <p v-if="parseError" class="pub-error" role="alert">{{ parseError }}</p>
        <p class="pub-hint">
          为避免泄露原始订阅地址，公开页面不会解析 <code>/d/&lt;code&gt;</code> 短链；短链对应的完整链接仅在后台短链详情和请求日志中展示。
        </p>
        <div class="pub-modal-actions">
          <button type="button" class="pub-btn pub-btn--ghost" @click="closeParse()">取消</button>
          <button
            type="button"
            class="pub-btn pub-btn--primary"
            :disabled="!parseInput.trim()"
            @click="confirmParse"
          >
            <ClipboardPaste :size="16" aria-hidden="true" />
            解析并回填
          </button>
        </div>
      </section>
    </div>
  </div>
</template>
