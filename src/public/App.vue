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
    ? `访问后自动顺延 ${days} 天`
    : `固定 ${days} 天，不自动续期`;
});
const shortPolicyText = computed(() => {
  if (!config.shortLink.enabled) return "短链功能已关闭";
  const days = config.shortLink.defaultTtlDays;
  return config.shortLink.slidingRenewal
    ? `默认 ${days} 天，访问后自动顺延`
    : `默认 ${days} 天，不自动续期`;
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
        <span class="pub-brand-name">{{ brandName }}</span>
      </a>
      <button
        class="pub-theme-btn"
        type="button"
        :title="currentThemeTitle"
        :aria-label="currentThemeTitle"
        @click="cycleTheme"
      >
        <component :is="currentTheme.icon" :size="16" :stroke-width="1.8" aria-hidden="true" />
        <span class="pub-theme-label">{{ currentTheme.label }}</span>
      </button>
    </header>

    <main class="pub-main">
      <div class="pub-page-head">
        <div>
          <h1>订阅转换</h1>
          <p>固定使用本站后端，生成订阅链接或本站短链。</p>
        </div>
      </div>

      <div class="pub-workspace">
        <section class="pub-card pub-form-card" aria-labelledby="form-title">
          <header class="pub-card-head">
            <h2 id="form-title">转换参数</h2>
            <button class="pub-link-btn" type="button" @click="resetForm">
              <RefreshCw :size="14" aria-hidden="true" />
              重置
            </button>
          </header>

          <form class="pub-form" novalidate @submit.prevent="generateLong">
            <div class="pub-field">
              <div class="pub-label-row">
                <label for="source-url">订阅链接</label>
                <span class="pub-label-hint">每行一个，或使用 <code>|</code> 分隔</span>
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
                <label for="target-type">生成类型</label>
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
                <span>
                  <SlidersHorizontal :size="15" aria-hidden="true" />
                  高级选项
                </span>
                <ChevronDown :size="16" aria-hidden="true" :class="{ 'is-open': advancedOpen }" />
              </button>
              <div v-show="advancedOpen" id="advanced-panel" class="pub-accordion-panel">
                <div class="pub-field-grid pub-field-grid--three">
                  <div class="pub-field">
                    <label for="include-remarks">包含节点</label>
                    <input id="include-remarks" v-model="form.includeRemarks" type="text" placeholder="支持正则" autocomplete="off" />
                  </div>
                  <div class="pub-field">
                    <label for="exclude-remarks">排除节点</label>
                    <input id="exclude-remarks" v-model="form.excludeRemarks" type="text" placeholder="支持正则" autocomplete="off" />
                  </div>
                  <div class="pub-field">
                    <label for="rename">节点命名</label>
                    <input id="rename" v-model="form.rename" type="text" placeholder="a@b`1@2" autocomplete="off" />
                  </div>
                  <div class="pub-field">
                    <label for="devid">远程设备 ID</label>
                    <input id="devid" v-model="form.devid" type="text" placeholder="Quantumult X 设备 ID" autocomplete="off" />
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

                <fieldset class="pub-check-group">
                  <legend>通用</legend>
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

                <fieldset class="pub-check-group">
                  <legend>客户端</legend>
                  <div class="pub-check-grid">
                    <label class="pub-check"><input v-model="form.newName" type="checkbox" /><span>Clash 新字段名</span></label>
                    <label class="pub-check"><input v-model="form.clashDoh" type="checkbox" /><span>Clash.DoH</span></label>
                    <label class="pub-check"><input v-model="form.surgeDoh" type="checkbox" /><span>Surge.DoH</span></label>
                    <label class="pub-check"><input v-model="form.singboxIpv6" type="checkbox" /><span>Sing-Box IPv6</span></label>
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
                {{ creatingShort ? "生成中..." : "生成短链" }}
              </button>
              <button type="button" class="pub-btn pub-btn--ghost" @click="openParse">
                <ClipboardPaste :size="17" aria-hidden="true" />
                解析链接
              </button>
            </div>
            <p v-if="!config.shortLink.enabled" class="pub-note pub-note--warn">本站已关闭短链功能。</p>
            <p v-if="shortError" class="pub-error">{{ shortError }}</p>
          </form>
        </section>

        <aside class="pub-aside">
          <section class="pub-card pub-result-card" aria-labelledby="result-title">
            <header class="pub-card-head">
              <h2 id="result-title">转换结果</h2>
              <span class="pub-status-pill" :class="{ 'is-ready': Boolean(longUrl || shortUrl) }">
                {{ longUrl || shortUrl ? "已生成" : "未生成" }}
              </span>
            </header>

            <div v-if="!longUrl && !shortUrl" class="pub-empty">
              <div class="pub-empty-icon" aria-hidden="true">
                <Link2 :size="19" />
              </div>
              <p>生成后在此显示链接</p>
            </div>

            <template v-else>
              <div class="pub-result-block">
                <div class="pub-result-head">
                  <span>订阅链接</span>
                  <button
                    type="button"
                    class="pub-copy-btn"
                    :disabled="!longUrl"
                    @click="copyText(longUrl, '订阅链接')"
                  >
                    <Copy :size="14" aria-hidden="true" /> 复制
                  </button>
                </div>
                <div class="pub-result-code">{{ longUrl || "尚未生成" }}</div>
                <p v-if="longStale" class="pub-warn">表单已修改，请重新生成。</p>
              </div>

              <div class="pub-result-block pub-result-block--short">
                <div class="pub-result-head">
                  <span>订阅短链</span>
                  <button
                    type="button"
                    class="pub-copy-btn"
                    :disabled="!shortUrl"
                    @click="copyText(shortUrl, '短链接')"
                  >
                    <Copy :size="14" aria-hidden="true" /> 复制
                  </button>
                </div>
                <div v-if="shortUrl" class="pub-result-code pub-result-code--short">{{ shortUrl }}</div>
                <p v-else-if="config.shortLink.enabled" class="pub-placeholder">点击「生成短链」创建</p>
                <p v-else class="pub-placeholder">短链功能已关闭</p>
                <p v-if="shortUrl && shortExpiresAt" class="pub-hint">
                  {{ formatDateTime(shortExpiresAt) }} 到期 · {{ shortRenewalHint }}
                </p>
                <p v-if="shortStale" class="pub-warn">表单已修改，短链仍指向生成时的参数。</p>
              </div>
            </template>
          </section>

          <section class="pub-card pub-info-card" aria-labelledby="info-title">
            <header class="pub-card-head">
              <h2 id="info-title">说明</h2>
            </header>
            <dl class="pub-info-list">
              <div>
                <dt>后端</dt>
                <dd>固定使用本站 <code>/sub</code></dd>
              </div>
              <div>
                <dt>短链</dt>
                <dd><code>/d/&lt;code&gt;</code> 直接返回转换结果并记入日志</dd>
              </div>
              <div>
                <dt>有效期</dt>
                <dd>{{ shortPolicyText }}</dd>
              </div>
            </dl>
            <details class="pub-details">
              <summary>手动拼接 /sub 接口</summary>
              <code class="pub-inline-code">{{ origin }}/sub?target=clash&amp;url=https%3A%2F%2Fexample.com%2Fsub</code>
            </details>
          </section>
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
          <h2 id="parse-title">解析链接</h2>
          <button class="pub-icon-btn" type="button" aria-label="关闭解析弹窗" @click="closeParse()">
            <X :size="18" aria-hidden="true" />
          </button>
        </header>
        <p class="pub-modal-desc">
          粘贴完整的 <code>/sub?...</code> 链接，自动回填表单。
        </p>
        <label class="pub-field-label" for="parse-input">转换链接</label>
        <textarea
          id="parse-input"
          ref="parseTextarea"
          v-model="parseInput"
          class="pub-mono"
          rows="6"
          placeholder="https://sub.example.com/sub?target=clash&url=..."
          spellcheck="false"
          autocomplete="off"
        ></textarea>
        <p v-if="parseError" class="pub-error" role="alert">{{ parseError }}</p>
        <p class="pub-hint">
          不会解析 <code>/d/&lt;code&gt;</code> 短链，避免暴露原始订阅地址。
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
