<script setup lang="ts">
import {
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
const advancedActive = ref<string[]>([]);
const manualActive = ref<string[]>([]);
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
  applyForm(createDefaultForm());
  advancedActive.value = [];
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
      <el-button
        class="pub-theme-btn"
        :icon="currentTheme.icon"
        :title="currentThemeTitle"
        :aria-label="currentThemeTitle"
        @click="cycleTheme"
      >
        <span class="pub-theme-label">{{ currentTheme.label }}</span>
      </el-button>
    </header>

    <main class="pub-main">
      <div class="pub-page-head">
        <h1>订阅转换</h1>
      </div>

      <div class="pub-workspace">
        <el-card shadow="never" class="pub-card pub-form-card">
          <div class="pub-card-head">
            <h2>转换参数</h2>
            <el-button link class="pub-reset-btn" :icon="RefreshCw" @click="resetForm">重置</el-button>
          </div>

          <form class="pub-form" novalidate @submit.prevent="generateLong">
            <div class="pub-field">
              <div class="pub-label-row">
                <label for="source-url">订阅链接</label>
                <span class="pub-label-hint">每行一个，或使用 <code>|</code> 分隔</span>
              </div>
              <el-input
                id="source-url"
                ref="sourceRef"
                v-model="form.sourceSubUrl"
                type="textarea"
                :rows="4"
                resize="none"
                :class="{ 'is-invalid': errors.sourceSubUrl }"
                :aria-invalid="Boolean(errors.sourceSubUrl)"
                aria-describedby="source-url-error"
                placeholder="https://example.com/subscription"
                spellcheck="false"
                autocomplete="off"
              />
              <el-text v-if="errors.sourceSubUrl" id="source-url-error" type="danger" size="small" class="pub-error">
                {{ errors.sourceSubUrl }}
              </el-text>
            </div>

            <div class="pub-field-grid">
              <div class="pub-field">
                <label for="target-type">生成类型</label>
                <el-select
                  id="target-type"
                  v-model="form.targetKey"
                  class="pub-select"
                  :class="{ 'is-invalid': errors.targetKey }"
                  :aria-invalid="Boolean(errors.targetKey)"
                  placeholder="选择生成类型"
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
                <div class="pub-label-row">
                  <label for="remote-config">远程配置</label>
                  <span class="pub-label-hint">可选</span>
                </div>
                <el-input
                  id="remote-config"
                  v-model="form.remoteConfig"
                  placeholder="https://example.com/config.ini"
                  autocomplete="off"
                  spellcheck="false"
                />
              </div>
            </div>

            <el-collapse v-model="advancedActive" class="pub-accordion">
              <el-collapse-item name="advanced">
                <template #title>
                  <span class="pub-collapse-title">
                    <el-icon><SlidersHorizontal /></el-icon>
                    高级选项
                  </span>
                </template>
                <div id="advanced-panel" class="pub-accordion-panel">
                  <div class="pub-field-grid pub-field-grid--three">
                    <div class="pub-field">
                      <label for="include-remarks">包含节点</label>
                      <el-input id="include-remarks" v-model="form.includeRemarks" placeholder="支持正则" autocomplete="off" />
                    </div>
                    <div class="pub-field">
                      <label for="exclude-remarks">排除节点</label>
                      <el-input id="exclude-remarks" v-model="form.excludeRemarks" placeholder="支持正则" autocomplete="off" />
                    </div>
                    <div class="pub-field">
                      <label for="rename">节点命名</label>
                      <el-input id="rename" v-model="form.rename" placeholder="a@b`1@2" autocomplete="off" />
                    </div>
                    <div class="pub-field">
                      <label for="devid">远程设备 ID</label>
                      <el-input id="devid" v-model="form.devid" placeholder="Quantumult X 设备 ID" autocomplete="off" />
                    </div>
                    <div class="pub-field">
                      <label for="interval">更新间隔 <span class="pub-label-hint">（天）</span></label>
                      <el-input
                        id="interval"
                        v-model="form.interval"
                        inputmode="numeric"
                        :class="{ 'is-invalid': errors.interval }"
                        :aria-invalid="Boolean(errors.interval)"
                        placeholder="例如 24"
                        autocomplete="off"
                      />
                      <el-text v-if="errors.interval" type="danger" size="small" class="pub-error">
                        {{ errors.interval }}
                      </el-text>
                    </div>
                    <div class="pub-field">
                      <label for="filename">订阅命名</label>
                      <el-input id="filename" v-model="form.filename" placeholder="客户端显示的文件名" autocomplete="off" />
                    </div>
                  </div>

                  <fieldset class="pub-check-group">
                    <legend>通用</legend>
                    <div class="pub-check-grid">
                      <el-checkbox v-model="form.emoji" class="pub-check">Emoji</el-checkbox>
                      <el-checkbox v-model="form.nodeList" class="pub-check">仅输出节点信息</el-checkbox>
                      <el-checkbox v-model="form.udp" class="pub-check">启用 UDP</el-checkbox>
                      <el-checkbox v-model="form.xudp" class="pub-check">启用 XUDP</el-checkbox>
                      <el-checkbox v-model="form.tfo" class="pub-check">启用 TFO</el-checkbox>
                      <el-checkbox v-model="form.sort" class="pub-check">基础节点排序</el-checkbox>
                      <el-checkbox v-model="form.expand" class="pub-check">展开规则全文</el-checkbox>
                      <el-checkbox v-model="form.appendType" class="pub-check">插入节点类型</el-checkbox>
                      <el-checkbox v-model="form.tls13" class="pub-check">开启 TLS 1.3</el-checkbox>
                      <el-checkbox v-model="form.scv" class="pub-check">跳过证书验证</el-checkbox>
                      <el-checkbox v-model="form.fdn" class="pub-check">过滤不支持节点</el-checkbox>
                    </div>
                  </fieldset>

                  <fieldset class="pub-check-group">
                    <legend>客户端</legend>
                    <div class="pub-check-grid">
                      <el-checkbox v-model="form.newName" class="pub-check">Clash 新字段名</el-checkbox>
                      <el-checkbox v-model="form.clashDoh" class="pub-check">Clash.DoH</el-checkbox>
                      <el-checkbox v-model="form.surgeDoh" class="pub-check">Surge.DoH</el-checkbox>
                      <el-checkbox v-model="form.singboxIpv6" class="pub-check">Sing-Box IPv6</el-checkbox>
                    </div>
                  </fieldset>
                </div>
              </el-collapse-item>
            </el-collapse>

            <div class="pub-actions">
              <el-button type="primary" native-type="submit" class="pub-action-primary" :icon="Link2">
                生成订阅链接
              </el-button>
              <el-button
                type="primary"
                plain
                class="pub-action-secondary"
                :icon="Scissors"
                :loading="creatingShort"
                :disabled="!config.shortLink.enabled"
                @click="generateShort"
              >
                {{ creatingShort ? "生成中..." : "生成短链" }}
              </el-button>
              <el-button class="pub-action-ghost" :icon="ClipboardPaste" @click="openParse">
                解析链接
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

        <aside class="pub-aside">
          <el-card shadow="never" class="pub-card pub-result-card">
            <div class="pub-card-head">
              <h2>转换结果</h2>
              <el-tag
                class="pub-status-pill"
                round
                effect="light"
                :type="longUrl || shortUrl ? 'success' : 'info'"
              >
                {{ longUrl || shortUrl ? "已生成" : "未生成" }}
              </el-tag>
            </div>

            <el-empty
              v-if="!longUrl && !shortUrl"
              class="pub-empty"
              :image-size="44"
              description="生成后在此显示链接"
            />

            <template v-else>
              <div class="pub-result-block">
                <div class="pub-result-head">
                  <span>订阅链接</span>
                  <el-button
                    link
                    type="primary"
                    size="small"
                    class="pub-copy-btn"
                    :icon="Copy"
                    :disabled="!longUrl"
                    @click="copyText(longUrl, '订阅链接')"
                  >
                    复制
                  </el-button>
                </div>
                <div class="pub-result-code">{{ longUrl || "尚未生成" }}</div>
                <el-text v-if="longStale" type="warning" size="small" class="pub-warn">
                  表单已修改，请重新生成。
                </el-text>
              </div>

              <div class="pub-result-block pub-result-block--short">
                <div class="pub-result-head">
                  <span>订阅短链</span>
                  <el-button
                    link
                    type="primary"
                    size="small"
                    class="pub-copy-btn"
                    :icon="Copy"
                    :disabled="!shortUrl"
                    @click="copyText(shortUrl, '短链接')"
                  >
                    复制
                  </el-button>
                </div>
                <div v-if="shortUrl" class="pub-result-code pub-result-code--short">{{ shortUrl }}</div>
                <el-text v-else-if="config.shortLink.enabled" type="info" size="small" class="pub-placeholder">
                  点击「生成短链」创建
                </el-text>
                <el-text v-else type="info" size="small" class="pub-placeholder">短链功能已关闭</el-text>
                <el-text v-if="shortUrl && shortExpiresAt" type="info" size="small" class="pub-hint">
                  {{ formatDateTime(shortExpiresAt) }} 到期 · {{ shortRenewalHint }}
                </el-text>
                <el-text v-if="shortStale" type="warning" size="small" class="pub-warn">
                  表单已修改，短链仍指向生成时的参数。
                </el-text>
              </div>
            </template>
          </el-card>

          <el-card shadow="never" class="pub-card pub-info-card">
            <div class="pub-card-head">
              <h2>说明</h2>
            </div>
            <el-descriptions :column="1" class="pub-info-descriptions">
              <el-descriptions-item label="短链">
                <code>/d/&lt;code&gt;</code> 直接返回转换结果并记入日志
              </el-descriptions-item>
              <el-descriptions-item label="有效期">{{ shortPolicyText }}</el-descriptions-item>
            </el-descriptions>
            <el-collapse v-model="manualActive" class="pub-manual-collapse">
              <el-collapse-item name="manual" title="手动拼接 /sub 接口">
                <code class="pub-inline-code">{{ origin }}/sub?target=clash&amp;url=https%3A%2F%2Fexample.com%2Fsub</code>
              </el-collapse-item>
            </el-collapse>
          </el-card>
        </aside>
      </div>
    </main>

    <el-dialog
      v-model="parseOpen"
      class="pub-dialog"
      width="520px"
      align-center
      title="解析链接"
      @opened="parseTextarea?.focus()"
    >
      <p class="pub-dialog-desc">
        粘贴完整的 <code>/sub?...</code> 链接，自动回填表单。
      </p>
      <label class="pub-field-label" for="parse-input">转换链接</label>
      <el-input
        id="parse-input"
        ref="parseTextarea"
        v-model="parseInput"
        type="textarea"
        :rows="6"
        resize="none"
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
