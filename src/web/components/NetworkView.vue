<script setup lang="ts">
import { t } from "@shared/i18n";
import type { ProxyCheckResult, RuntimeSettings } from "@shared/types";
import { Globe, Monitor, Network, RefreshCw, ShieldCheck, Wifi, Zap } from "lucide-vue-next";
import { computed, nextTick, onBeforeUnmount, onMounted, reactive, ref, watch } from "vue";
import type { ComponentPublicInstance } from "vue";
import { api } from "../api";
import { useDraft } from "../composables/useDraft";
import { DEFAULT_SETTINGS } from "../settingsDefaults";
import DraftSaveBar from "./ui/DraftSaveBar.vue";
import UiButton from "./ui/UiButton.vue";
import UiPageLoading from "./ui/UiPageLoading.vue";

const emit = defineEmits<{
  notify: [msg: string, tone?: "ok" | "err"];
  dirtyChange: [dirty: boolean, count: number];
}>();

const {
  draft: form,
  dirty,
  dirtyCount,
  commit,
  reset,
} = useDraft<RuntimeSettings>(DEFAULT_SETTINGS);

const loading = ref(true);
const loaded = ref(false);
const loadError = ref("");
const saving = ref(false);
const saveError = ref("");
const fieldErrors = reactive<Record<string, string>>({});

const PROXY_SCHEMES = ["http:", "https:", "socks5:", "socks5h:"];
const MAX_PROXY_URL_CHARS = 2048;
const MAX_PROXY_BYPASS_CHARS = 4096;
const MAX_PROXY_BYPASS_ENTRIES = 256;

function clearFieldErrors() {
  for (const key of Object.keys(fieldErrors)) delete fieldErrors[key];
}

watch(
  () => form.proxyUrl,
  () => {
    delete fieldErrors.proxyUrl;
    saveError.value = "";
  },
);
watch(
  () => form.proxyBypass,
  () => {
    delete fieldErrors.proxyBypass;
    saveError.value = "";
  },
);
watch(
  () => form.proxyMode,
  (mode) => {
    if (mode !== "proxy") delete fieldErrors.proxyUrl;
    saveError.value = "";
  },
);

// 草稿改动后旧的检测结果不再可信，直接收起，避免误读。
watch(
  [() => form.proxyMode, () => form.proxyUrl, () => form.proxyBypass],
  () => {
    proxyCheckResult.value = null;
    proxyCheckError.value = "";
  },
);

watch(
  [dirty, dirtyCount],
  ([isDirty, count]) => emit("dirtyChange", isDirty, isDirty ? count : 0),
  { immediate: true },
);
onBeforeUnmount(() => emit("dirtyChange", false, 0));

type ProxyMode = RuntimeSettings["proxyMode"];

// 三种出口方式以分段控件呈现：系统代理 / 直连 / 自定义代理。
const PROXY_MODE_VALUES: ProxyMode[] = ["system", "direct", "proxy"];
const PROXY_MODES = computed<
  { value: ProxyMode; label: string; hint: string; icon: typeof Monitor }[]
>(() => [
  { value: "system", label: t("系统代理"), hint: t("跟随 HTTP_PROXY 等系统变量"), icon: Monitor },
  { value: "direct", label: t("直连"), hint: t("忽略所有代理，直接连接"), icon: Zap },
  { value: "proxy", label: t("代理"), hint: t("使用下方自定义地址"), icon: Globe },
]);
const isProxyMode = computed(() => form.proxyMode === "proxy");
const modeButtons = ref<(HTMLButtonElement | null)[]>([]);
const proxyChecking = ref(false);
const proxyCheckResult = ref<ProxyCheckResult | null>(null);
const proxyCheckError = ref("");
const hasProxyCheck = computed(() => Boolean(proxyCheckResult.value || proxyCheckError.value));
const proxyCheckModeLabel = computed(
  () =>
    PROXY_MODES.value.find((option) => option.value === proxyCheckResult.value?.mode)?.label ??
    proxyCheckResult.value?.mode ??
    "",
);
const proxyExitLocation = computed(() => {
  const geo = proxyCheckResult.value?.exit.geo;
  if (!geo) return "";
  const parts = [geo.country, geo.region, geo.city].filter(
    (part): part is string => Boolean(part && part.trim()),
  );
  return [...new Set(parts)].join(" · ");
});
const proxyExitOperator = computed(() => {
  const geo = proxyCheckResult.value?.exit.geo;
  if (!geo) return "";
  const parts: string[] = [];
  for (const value of [geo.isp, geo.organization]) {
    if (value && value.trim() && !parts.includes(value)) parts.push(value);
  }
  if (typeof geo.asn === "number") parts.push(`AS${geo.asn}`);
  return parts.join(" · ");
});
const proxyCheckSystemRows = computed(() => {
  const system = proxyCheckResult.value?.system;
  if (!system) return [];
  return [
    { label: "HTTP_PROXY", value: system.httpProxy },
    { label: "HTTPS_PROXY", value: system.httpsProxy },
    { label: "ALL_PROXY", value: system.allProxy },
    { label: "NO_PROXY", value: system.noProxy },
  ].filter((row) => row.value);
});

function setModeButtonRef(el: Element | ComponentPublicInstance | null, index: number) {
  modeButtons.value[index] = el instanceof HTMLButtonElement ? el : null;
}

function setProxyMode(next: ProxyMode) {
  if (form.proxyMode === next) return;
  form.proxyMode = next;
}

async function runProxyCheck() {
  if (proxyChecking.value) return;
  proxyChecking.value = true;
  proxyCheckError.value = "";
  try {
    proxyCheckResult.value = await api.checkProxy({
      proxyMode: form.proxyMode,
      proxyUrl: form.proxyUrl.trim(),
      proxyBypass: form.proxyBypass.trim(),
    });
  } catch (err) {
    proxyCheckResult.value = null;
    proxyCheckError.value = err instanceof Error ? err.message : t("未知错误");
  } finally {
    proxyChecking.value = false;
  }
}

function onProxyModeKeydown(event: KeyboardEvent) {
  const order = PROXY_MODES.value.map((option) => option.value);
  const current = order.indexOf(form.proxyMode);
  let next = current;
  switch (event.key) {
    case "ArrowRight":
    case "ArrowDown":
      next = (current + 1) % order.length;
      break;
    case "ArrowLeft":
    case "ArrowUp":
      next = (current - 1 + order.length) % order.length;
      break;
    case "Home":
      next = 0;
      break;
    case "End":
      next = order.length - 1;
      break;
    default:
      return;
  }
  event.preventDefault();
  form.proxyMode = order[next]!;
  void nextTick(() => modeButtons.value[next]?.focus());
}

function validateProxyUrl(raw: string, mode: ProxyMode): string {
  const value = raw.trim();
  if (!value) return mode === "proxy" ? t("选择自定义代理时请填写代理地址") : "";
  if (value.length > MAX_PROXY_URL_CHARS) {
    return t("代理地址不能超过 {max} 个字符", { max: MAX_PROXY_URL_CHARS });
  }
  try {
    const url = new URL(value);
    if (!PROXY_SCHEMES.includes(url.protocol.toLowerCase())) {
      return t("代理地址仅支持 http、https、socks5 或 socks5h 协议");
    }
    if (!url.hostname) return t("代理地址缺少主机名");
    if ((url.pathname && url.pathname !== "/") || url.search || url.hash) {
      return t("代理地址不能包含路径、查询参数或片段");
    }
  } catch {
    return t("代理地址格式无效");
  }
  return "";
}

function validateBypass(raw: string): string {
  const value = raw.trim();
  if (!value) return "";
  if (value.length > MAX_PROXY_BYPASS_CHARS) {
    return t("不使用代理的地址不能超过 {max} 个字符", { max: MAX_PROXY_BYPASS_CHARS });
  }
  const entries = value.split(/[,\s;]+/).filter(Boolean);
  if (entries.length > MAX_PROXY_BYPASS_ENTRIES) {
    return t("不使用代理的地址最多支持 256 个条目");
  }
  return "";
}

function collectErrors(): Record<string, string> {
  const errors: Record<string, string> = {};
  const urlError = validateProxyUrl(form.proxyUrl, form.proxyMode);
  if (urlError) errors.proxyUrl = urlError;
  const bypassError = validateBypass(form.proxyBypass);
  if (bypassError) errors.proxyBypass = bypassError;
  return errors;
}

async function scrollToFirstError() {
  await nextTick();
  const formEl = document.getElementById("network-form");
  const target = formEl?.querySelector<HTMLElement>(".st-field-invalid, .st-field-error");
  target?.scrollIntoView({ block: "center", behavior: "smooth" });
}

async function loadSettings() {
  loading.value = true;
  loadError.value = "";
  try {
    const settings = { ...DEFAULT_SETTINGS, ...(await api.getSettings()) };
    if (!PROXY_MODE_VALUES.some((mode) => mode === settings.proxyMode)) {
      settings.proxyMode = "direct";
    }
    commit(settings);
    loaded.value = true;
  } catch (err) {
    const message = err instanceof Error ? err.message : t("未知错误");
    loadError.value = message;
    if (loaded.value) {
      emit("notify", t("加载网络设置失败：{reason}", { reason: message }), "err");
    }
  } finally {
    loading.value = false;
  }
}

async function save() {
  if (saving.value || !dirty.value) return;
  const errors = collectErrors();
  clearFieldErrors();
  Object.assign(fieldErrors, errors);
  saveError.value = "";
  if (Object.keys(errors).length > 0) {
    // 代理字段在其它的出口方式下会被折叠，存在错误时先展开，避免出现看不到的错误。
    if (errors.proxyUrl || errors.proxyBypass) form.proxyMode = "proxy";
    await scrollToFirstError();
    return;
  }
  saving.value = true;
  try {
    const saved = await api.saveSettings({
      ...form,
      proxyUrl: form.proxyUrl.trim(),
      proxyBypass: form.proxyBypass.trim(),
    });
    commit({ ...DEFAULT_SETTINGS, ...saved });
    emit("notify", t("网络设置已保存并立即生效"), "ok");
  } catch (err) {
    const message = err instanceof Error ? err.message : t("未知错误");
    if (/绕过|不使用代理/.test(message)) {
      clearFieldErrors();
      fieldErrors.proxyBypass = message;
      await scrollToFirstError();
    } else if (/代理/.test(message)) {
      clearFieldErrors();
      fieldErrors.proxyUrl = message;
      await scrollToFirstError();
    } else {
      saveError.value = message;
      await nextTick();
      document.getElementById("network-form")?.scrollIntoView({ block: "start", behavior: "smooth" });
    }
  } finally {
    saving.value = false;
  }
}

function discardChanges() {
  if (saving.value || !dirty.value) return;
  reset();
  clearFieldErrors();
  saveError.value = "";
  emit("notify", t("已放弃未保存的更改"), "ok");
}

onMounted(() => {
  void loadSettings();
});
</script>

<template>
  <div class="st-page st-settings-page st-network-page">
    <DraftSaveBar
      :dirty="dirty"
      :dirty-count="dirtyCount"
      :saving="saving"
      :hint="t('保存后立即生效，支持 Ctrl/⌘ + S 快捷保存')"
      :compact-hint="t('保存后立即生效')"
      :save-label="t('保存设置')"
      @save="save"
      @reset="discardChanges"
    />

    <UiPageLoading v-if="loading && !loaded" :label="t('正在加载网络设置...')" />

    <div
      v-else-if="loadError && !loaded"
      class="st-card flex flex-col items-center gap-3 px-5 py-14 text-center"
    >
      <p class="text-sm font-medium text-danger">{{ t("加载网络设置失败：{reason}", { reason: loadError }) }}</p>
      <UiButton @click="loadSettings" variant="quiet" size="sm">
        <RefreshCw class="h-3.5 w-3.5" />
        {{ t("重新加载") }}
      </UiButton>
    </div>

    <template v-else>
      <form id="network-form" class="st-settings-grid" @submit.prevent="save">
        <el-alert
          v-if="saveError"
          :title="t('保存设置失败：{error}', { error: saveError })"
          type="error"
          :closable="false"
          show-icon
          class="st-el-alert lg:col-span-2"
        />

        <section id="settings-network" class="st-card st-settings-section lg:col-span-2">
          <header class="st-settings-section-head st-network-head">
            <div class="st-settings-head-main">
              <span class="st-head-icon st-head-icon--blue"><Network class="h-3.5 w-3.5" /></span>
              <div>
                <h3>{{ t("网络代理") }}</h3>
                <p class="st-network-head-desc">{{ t("选择项目自身对外 HTTP(S) 请求的出口方式，保存后立即生效") }}</p>
              </div>
            </div>
          </header>
          <div class="st-settings-section-body">
            <div class="st-network-modes" role="radiogroup" :aria-label="t('网络出口方式')">
              <button
                v-for="(option, index) in PROXY_MODES"
                :key="option.value"
                :ref="(el) => setModeButtonRef(el, index)"
                type="button"
                role="radio"
                class="st-network-mode"
                :class="{ 'is-active': form.proxyMode === option.value }"
                :aria-checked="form.proxyMode === option.value"
                :tabindex="form.proxyMode === option.value ? 0 : -1"
                @click="setProxyMode(option.value)"
                @keydown="onProxyModeKeydown"
              >
                <span class="st-network-mode-icon" aria-hidden="true">
                  <component :is="option.icon" />
                </span>
                <span class="st-network-mode-copy">
                  <strong>{{ option.label }}</strong>
                  <small>{{ option.hint }}</small>
                </span>
              </button>
            </div>

            <div
              class="st-network-reveal"
              :class="{ 'is-open': isProxyMode }"
              :inert="!isProxyMode"
              :aria-hidden="!isProxyMode"
            >
              <div class="st-network-reveal-inner">
                <div class="st-network-fields">
                  <div class="st-network-field">
                    <label class="st-label st-label--required" for="network-proxy-url">{{ t("代理地址") }}</label>
                    <el-input
                      id="network-proxy-url"
                      v-model="form.proxyUrl"
                      class="mono"
                      placeholder="http://127.0.0.1:7890"
                      :aria-label="t('代理地址')"
                      :class="{ 'st-field-invalid': Boolean(fieldErrors.proxyUrl) }"
                      :aria-invalid="Boolean(fieldErrors.proxyUrl)"
                    />
                    <p v-if="fieldErrors.proxyUrl" class="st-field-error" role="alert">
                      {{ fieldErrors.proxyUrl }}
                    </p>
                    <p v-else class="st-hint">
                      {{ t("常见写法：http://127.0.0.1:7890（HTTP/HTTPS 代理）、socks5h://127.0.0.1:1080（SOCKS5，域名交给代理解析），均可携带用户名与密码。") }}
                    </p>
                  </div>

                  <div class="st-network-field">
                    <label class="st-label" for="network-proxy-bypass">{{ t("不使用代理的地址（可选）") }}</label>
                    <el-input
                      id="network-proxy-bypass"
                      v-model="form.proxyBypass"
                      type="textarea"
                      :rows="3"
                      class="mono"
                      placeholder="example.com, .internal, 192.168.1.0/24"
                      :aria-label="t('不使用代理的地址（可选）')"
                      :class="{ 'st-field-invalid': Boolean(fieldErrors.proxyBypass) }"
                      :aria-invalid="Boolean(fieldErrors.proxyBypass)"
                    />
                    <p v-if="fieldErrors.proxyBypass" class="st-field-error" role="alert">
                      {{ fieldErrors.proxyBypass }}
                    </p>
                    <p v-else class="st-hint">
                      {{ t("支持域名（含子域）、IP 与 CIDR，多个条目用逗号或换行分隔；回环、内网网段与 Docker 内部主机始终直连，无需重复填写。") }}
                    </p>
                  </div>
                </div>
              </div>
            </div>

            <div class="st-network-check-bar">
              <p class="st-network-foot">
                {{ t("系统代理读取 HTTP_PROXY / HTTPS_PROXY / ALL_PROXY / NO_PROXY；直连忽略所有代理；本机回环、内网地址与 Docker 内部通信始终直连。") }}
              </p>
              <UiButton
                type="button"
                variant="quiet"
                size="sm"
                :loading="proxyChecking"
                :disabled="proxyChecking"
                @click="runProxyCheck"
              >
                <Wifi class="h-3.5 w-3.5" />
                {{ proxyChecking ? t("检测中…") : t("检测出口") }}
              </UiButton>
            </div>

            <div class="st-network-reveal" :class="{ 'is-open': hasProxyCheck }">
              <div class="st-network-reveal-inner">
                <div class="st-network-check">
                  <p v-if="proxyCheckError" class="st-field-error" role="alert">{{ proxyCheckError }}</p>
                  <template v-else-if="proxyCheckResult">
                    <p class="st-network-check-head">
                      {{ t("出口（使用未保存的设置）") }} · {{ proxyCheckModeLabel }}
                    </p>
                    <div v-if="proxyCheckResult.exit.ok" class="st-network-exit">
                      <span class="st-network-exit-label">{{ t("出口 IP") }}</span>
                      <strong class="st-network-exit-ip mono">{{ proxyCheckResult.exit.ip }}</strong>
                      <p v-if="proxyExitLocation" class="st-network-exit-geo">{{ proxyExitLocation }}</p>
                      <p v-if="proxyExitOperator" class="st-network-exit-isp">{{ proxyExitOperator }}</p>
                      <p class="st-network-check-meta">
                        {{
                          t("来源 {source} · {ms} 毫秒", {
                            source: proxyCheckResult.exit.source,
                            ms: proxyCheckResult.exit.elapsedMs,
                          })
                        }}
                      </p>
                    </div>
                    <p v-else class="st-field-error" role="alert">
                      {{ proxyCheckResult.exit.error || t("未能获取出口 IP") }}
                    </p>
                    <div v-if="proxyCheckSystemRows.length" class="st-network-check-env">
                      <div
                        v-for="row in proxyCheckSystemRows"
                        :key="row.label"
                        class="st-network-check-env-row"
                      >
                        <span>{{ row.label }}</span>
                        <span class="mono break-all">{{ row.value }}</span>
                      </div>
                    </div>
                    <p v-else-if="proxyCheckResult.mode === 'system'" class="st-hint">
                      {{ t("未检测到系统代理环境变量") }}
                    </p>
                  </template>
                </div>
              </div>
            </div>
          </div>
        </section>

        <section id="settings-network-scope" class="st-card st-settings-section lg:col-span-2">
          <header class="st-settings-section-head">
            <div class="st-settings-head-main">
              <span class="st-head-icon st-head-icon--blue"><ShieldCheck class="h-3.5 w-3.5" /></span>
              <h3>{{ t("代理生效范围") }}</h3>
            </div>
          </header>
          <div class="st-settings-section-body">
            <div class="st-network-scope">
              <div class="st-network-scope-card">
                <h4>{{ t("统一走代理") }}</h4>
                <ul>
                  <li>{{ t("规则检验与规则解析的外部规则地址、规则集拉取") }}</li>
                  <li>{{ t("订阅源抓取、聚合分组拉取与节点脱敏来源抓取") }}</li>
                  <li>{{ t("告警 Webhook、版本检查、后端探测与远程转换后端请求") }}</li>
                  <li>{{ t("托管转换器镜像仓库摘要查询等后端 HTTP(S) 请求") }}</li>
                </ul>
              </div>
              <div class="st-network-scope-card">
                <h4>{{ t("始终直连") }}</h4>
                <ul>
                  <li>{{ t("本地回环、内网地址、本地域名与您填写的绕过地址") }}</li>
                  <li>{{ t("系统代理模式下由 NO_PROXY 命中的地址") }}</li>
                  <li>{{ t("Docker Engine API、托管容器健康检查与 Docker 内部通信") }}</li>
                  <li>{{ t("选择代理或系统代理后，若代理不可用，外部请求会直接失败，不会回退直连") }}</li>
                </ul>
              </div>
            </div>
            <p class="st-hint mt-3">
              {{ t("宿主机运行 OpenClash / mihomo 并开启 Fake-IP 时，容器默认继承宿主机 DNS；建议在容器启动参数中指定真实 DNS，若 DNS 仍被劫持，可选择自定义代理并填写 http / socks5h 地址，由代理解析域名。") }}
            </p>
          </div>
        </section>
      </form>
    </template>
  </div>
</template>

<style scoped>
.st-network-head-desc {
  margin: 3px 0 0;
  color: var(--st-ink-3);
  font-size: 12px;
  line-height: 1.5;
}

.st-network-modes {
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  gap: 10px;
  min-width: 0;
}

.st-network-mode {
  display: flex;
  align-items: flex-start;
  gap: 10px;
  min-width: 0;
  padding: 12px 14px;
  border: 1px solid var(--st-line);
  border-radius: 12px;
  background: var(--st-bg-soft);
  color: var(--st-ink-2);
  text-align: left;
  cursor: pointer;
  transition:
    border-color var(--st-t-fast) var(--st-ease),
    background-color var(--st-t-fast) var(--st-ease),
    box-shadow var(--st-t-fast) var(--st-ease),
    color var(--st-t-fast) var(--st-ease);
}

.st-network-mode:hover {
  border-color: var(--st-line-2);
  background: var(--st-bg);
}

.st-network-mode.is-active {
  border-color: color-mix(in srgb, var(--st-brand) 42%, var(--st-line));
  background: color-mix(in srgb, var(--st-brand) 8%, var(--st-bg));
  color: var(--st-ink);
  box-shadow: 0 0 0 3px color-mix(in srgb, var(--st-brand) 12%, transparent);
}

.st-network-mode:focus-visible {
  outline: 2px solid var(--st-brand);
  outline-offset: 2px;
}

.st-network-mode-icon {
  display: grid;
  place-items: center;
  flex: none;
  width: 28px;
  height: 28px;
  border-radius: 9px;
  background: var(--st-bg);
  color: var(--st-ink-3);
}

.st-network-mode.is-active .st-network-mode-icon {
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
}

.st-network-mode-icon svg {
  width: 16px;
  height: 16px;
}

.st-network-mode-copy {
  display: grid;
  gap: 2px;
  min-width: 0;
}

.st-network-mode-copy strong {
  color: inherit;
  font-size: 13px;
  font-weight: 650;
  line-height: 1.4;
}

.st-network-mode-copy small {
  color: var(--st-ink-3);
  font-size: 11.5px;
  line-height: 1.45;
  overflow-wrap: anywhere;
}

/* 高度 + 透明度过渡：展开代理字段时页面平滑撑开，避免整块跳动。 */
.st-network-reveal {
  display: grid;
  grid-template-rows: 0fr;
  min-width: 0;
  opacity: 0;
  visibility: hidden;
  transition:
    grid-template-rows 0.38s cubic-bezier(0.22, 1, 0.36, 1),
    opacity 0.22s var(--st-ease),
    visibility 0s linear 0.38s;
}

.st-network-reveal.is-open {
  grid-template-rows: 1fr;
  opacity: 1;
  visibility: visible;
  transition:
    grid-template-rows 0.38s cubic-bezier(0.22, 1, 0.36, 1),
    opacity 0.28s var(--st-ease) 0.04s,
    visibility 0s linear 0s;
}

.st-network-reveal-inner {
  min-width: 0;
  min-height: 0;
  overflow: hidden;
}

.st-network-fields {
  display: grid;
  gap: 16px;
  padding-top: 16px;
}

.st-network-check-bar {
  display: flex;
  flex-wrap: wrap;
  align-items: flex-start;
  justify-content: space-between;
  gap: 10px 12px;
  margin-top: 14px;
}

.st-network-foot {
  flex: 1 1 240px;
  margin: 0;
  color: var(--st-ink-3);
  font-size: 12px;
  line-height: 1.6;
  overflow-wrap: anywhere;
}

.st-network-check {
  display: grid;
  gap: 8px;
  margin-top: 12px;
  padding: 12px 14px;
  border: 1px solid var(--st-line);
  border-radius: 12px;
  background: var(--st-bg-soft);
}

.st-network-check-head {
  margin: 0;
  color: var(--st-ink-3);
  font-size: 11.5px;
  line-height: 1.5;
}

.st-network-check-env {
  display: grid;
  gap: 4px;
}

.st-network-check-env-row {
  display: flex;
  gap: 8px;
  min-width: 0;
  color: var(--st-ink-2);
  font-size: 11.5px;
  line-height: 1.5;
  overflow-wrap: anywhere;
}

.st-network-check-env-row > span:first-child {
  flex: none;
  color: var(--st-ink-3);
}

.st-network-exit {
  display: grid;
  gap: 2px;
  min-width: 0;
}

.st-network-exit-label {
  color: var(--st-ink-3);
  font-size: 11.5px;
  line-height: 1.4;
}

.st-network-exit-ip {
  color: var(--st-ink);
  font-size: 19px;
  font-weight: 700;
  line-height: 1.3;
  overflow-wrap: anywhere;
}

.st-network-exit-geo {
  margin: 2px 0 0;
  color: var(--st-ink);
  font-size: 13px;
  font-weight: 600;
  line-height: 1.45;
}

.st-network-exit-isp {
  margin: 0;
  color: var(--st-ink-3);
  font-size: 12px;
  line-height: 1.5;
  overflow-wrap: anywhere;
}

.st-network-check-meta {
  margin: 2px 0 0;
  color: var(--st-ink-3);
  font-size: 11.5px;
  line-height: 1.5;
}

@media (prefers-reduced-motion: reduce) {
  .st-network-reveal,
  .st-network-reveal.is-open {
    transition: none;
  }
}

.st-network-field {
  display: grid;
  gap: 6px;
  min-width: 0;
}

.st-network-scope {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 12px;
}

.st-network-scope-card {
  min-width: 0;
  padding: 14px;
  border: 1px solid var(--st-line);
  border-radius: 12px;
  background: var(--st-bg-soft);
}

.st-network-scope-card h4 {
  margin: 0;
  color: var(--st-ink);
  font-size: 13px;
  font-weight: 700;
}

.st-network-scope-card ul {
  display: grid;
  gap: 5px;
  margin: 8px 0 0;
  padding-left: 18px;
  color: var(--st-ink-2);
  font-size: 12px;
  line-height: 1.6;
  overflow-wrap: anywhere;
}

@media (max-width: 639px) {
  .st-network-head {
    flex-wrap: wrap;
  }

  .st-network-modes {
    grid-template-columns: minmax(0, 1fr);
    gap: 8px;
  }

  .st-network-mode {
    align-items: center;
    padding: 10px 12px;
  }

  .st-network-check-bar {
    flex-direction: column;
    align-items: stretch;
  }

  .st-network-check-bar .st-network-foot {
    flex: none;
  }

  .st-network-exit-ip {
    font-size: 16px;
  }

  .st-network-check-meta {
    font-size: 11px;
  }

  .st-network-scope {
    grid-template-columns: minmax(0, 1fr);
  }
}
</style>
