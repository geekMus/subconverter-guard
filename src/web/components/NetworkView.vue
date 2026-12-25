<script setup lang="ts">
import { t } from "@shared/i18n";
import type { RuntimeSettings } from "@shared/types";
import { Network, RefreshCw, ShieldCheck } from "lucide-vue-next";
import { computed, nextTick, onBeforeUnmount, onMounted, reactive, ref, watch } from "vue";
import { api } from "../api";
import { useDraft } from "../composables/useDraft";
import { DEFAULT_SETTINGS } from "../settingsDefaults";
import DraftSaveBar from "./ui/DraftSaveBar.vue";
import UiButton from "./ui/UiButton.vue";
import UiPageLoading from "./ui/UiPageLoading.vue";
import UiSwitch from "./ui/UiSwitch.vue";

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
  () => form.proxyEnabled,
  () => {
    if (!form.proxyEnabled) delete fieldErrors.proxyUrl;
    saveError.value = "";
  },
);

watch(
  [dirty, dirtyCount],
  ([isDirty, count]) => emit("dirtyChange", isDirty, isDirty ? count : 0),
  { immediate: true },
);
onBeforeUnmount(() => emit("dirtyChange", false, 0));

const proxySummary = computed(() => {
  const raw = form.proxyUrl.trim();
  if (!raw) return "";
  try {
    const url = new URL(raw);
    return url.host ? `${url.protocol}//${url.host}` : "";
  } catch {
    return "";
  }
});

function validateProxyUrl(raw: string, enabled: boolean): string {
  const value = raw.trim();
  if (!value) return enabled ? t("启用全局代理时请填写代理地址") : "";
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
  const urlError = validateProxyUrl(form.proxyUrl, form.proxyEnabled);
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
    commit(settings);
    loaded.value = true;
  } catch (err) {
    const message = err instanceof Error ? err.message : t("未知错误");
    loadError.value = message;
    emit("notify", t("加载网络设置失败：{reason}", { reason: message }), "err");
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
      v-if="dirty"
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
                <h3>{{ t("全局代理") }}</h3>
                <p class="st-network-head-desc">{{ t("统一设置项目对外网络访问是否经过代理") }}</p>
              </div>
            </div>
            <div class="st-network-switch">
              <span>{{ form.proxyEnabled ? t("已启用") : t("未启用") }}</span>
              <UiSwitch v-model="form.proxyEnabled" :label="t('启用全局代理')" />
            </div>
          </header>
          <div class="st-settings-section-body">
            <div class="st-network-status" :class="{ 'is-active': form.proxyEnabled }">
              <span class="st-network-status-icon" aria-hidden="true"><Network /></span>
              <div class="st-network-status-copy">
                <strong>{{ form.proxyEnabled ? t("全局代理已启用") : t("当前为直连模式") }}</strong>
                <p v-if="form.proxyEnabled">
                  {{
                    proxySummary
                      ? t("项目自身的外部 HTTP(S) 请求将统一通过 {proxy} 转发并由代理解析目标域名。", {
                          proxy: proxySummary,
                        })
                      : t("填写代理地址并保存后将立即生效。")
                  }}
                </p>
                <p v-else>{{ t("项目自身的外部 HTTP(S) 请求将直接访问网络，不使用代理。") }}</p>
              </div>
            </div>

            <div v-if="form.proxyEnabled" class="st-network-fields">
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
                  {{ t("支持 http://、https://、socks5:// 与 socks5h://，可包含认证信息；启用后目标域名解析与外部连接均由代理负责。") }}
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
                  <li>{{ t("Docker Engine API、托管容器健康检查与 Docker 内部通信") }}</li>
                  <li>{{ t("启用代理后若代理不可用，外部请求会直接失败，不会回退直连") }}</li>
                </ul>
              </div>
            </div>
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

.st-network-switch {
  display: flex;
  align-items: center;
  gap: 8px;
  flex: none;
  color: var(--st-ink-2);
  font-size: 12px;
  font-weight: 600;
}

.st-network-status {
  display: flex;
  align-items: flex-start;
  gap: 12px;
  min-width: 0;
  padding: 14px 16px;
  border: 1px solid var(--st-line);
  border-radius: 14px;
  background: var(--st-bg-soft);
}

.st-network-status.is-active {
  border-color: color-mix(in srgb, var(--st-brand) 28%, var(--st-line));
  background: color-mix(in srgb, var(--st-brand) 8%, var(--st-bg));
}

.st-network-status-icon {
  display: grid;
  place-items: center;
  flex: none;
  width: 36px;
  height: 36px;
  border-radius: 11px;
  background: var(--st-bg);
  color: var(--st-ink-3);
}

.st-network-status.is-active .st-network-status-icon {
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
}

.st-network-status-icon svg {
  width: 18px;
  height: 18px;
}

.st-network-status-copy {
  min-width: 0;
}

.st-network-status-copy strong {
  display: block;
  color: var(--st-ink);
  font-size: 13.5px;
  line-height: 1.4;
}

.st-network-status-copy p {
  margin: 4px 0 0;
  color: var(--st-ink-3);
  font-size: 12px;
  line-height: 1.6;
  overflow-wrap: anywhere;
}

.st-network-fields {
  display: grid;
  gap: 16px;
  margin-top: 16px;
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

  .st-network-switch {
    width: 100%;
    justify-content: space-between;
  }

  .st-network-status {
    gap: 10px;
    padding: 12px;
  }

  .st-network-scope {
    grid-template-columns: minmax(0, 1fr);
  }
}
</style>
