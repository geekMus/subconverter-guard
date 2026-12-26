<script setup lang="ts">
import { t } from "@shared/i18n";
import type { RuntimeSettings, StarGateStatus, StarPollResult } from "@shared/types";
import {
  CheckCircle2,
  CircleAlert,
  Copy,
  ExternalLink,
  Github,
  Loader2,
  Network,
  RefreshCw,
  ShieldCheck,
  Star,
  Unlink,
} from "lucide-vue-next";
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { api } from "../api";
import { useDraft } from "../composables/useDraft";
import { STAR_STATUS_EVENT, useStarStatus } from "../composables/useStarStatus";
import { formatFullTime } from "../format";
import { DEFAULT_SETTINGS } from "../settingsDefaults";
import DraftSaveBar from "./ui/DraftSaveBar.vue";
import EmptyState from "./ui/EmptyState.vue";
import UiButton from "./ui/UiButton.vue";
import UiPageLoading from "./ui/UiPageLoading.vue";
import UiSwitch from "./ui/UiSwitch.vue";

const emit = defineEmits<{
  notify: [msg: string, tone?: "ok" | "err"];
  dirtyChange: [dirty: boolean, count: number];
  openNetwork: [];
}>();

const { draft, dirty, dirtyCount, commit, reset } = useDraft<RuntimeSettings>(DEFAULT_SETTINGS);
const { starStatus, setStarStatus } = useStarStatus();

// 规划中的可受保护功能清单（当前仅作配置登记，不拦截任何既有转换链路）。
const FEATURE_CATALOG = computed(() => [
  {
    key: "subscription-audit",
    label: t("订阅审计（规划中）"),
    desc: t("周期性订阅使用趋势与异常访问分析导出。"),
  },
  {
    key: "rule-diff-batch",
    label: t("规则批量对比（规划中）"),
    desc: t("多条规则并行检验、版本差异与失效规则集巡检。"),
  },
]);

interface DeviceFlow {
  flowId: string;
  userCode: string;
  verificationUri: string;
  verificationUriComplete: string | null;
  interval: number;
  expiresAt: number;
}

const loading = ref(true);
const loaded = ref(false);
const loadError = ref("");
const saving = ref(false);
const saveError = ref("");
const actionError = ref("");
const status = computed<StarGateStatus | null>(() => starStatus.value);
const refreshing = ref(false);
const resetting = ref(false);
const starting = ref(false);
const flow = ref<DeviceFlow | null>(null);
const flowMessage = ref("");
const pollPending = ref(false);
let pollTimer: number | undefined;
let polling = false;

const session = computed(() => status.value?.session ?? null);
const protectedFeatures = computed(() => draft.starGate.protectedFeatures ?? []);
const customProtectedFeatures = computed(() => {
  const known = new Set(FEATURE_CATALOG.value.map((item) => item.key));
  return protectedFeatures.value.filter((item) => !known.has(item));
});
const resolvedClientId = computed(() => status.value?.clientId ?? "");
const resolvedRepo = computed(() => status.value?.repo ?? "");
const repoUrl = computed(() => (resolvedRepo.value ? `https://github.com/${resolvedRepo.value}` : ""));
const configReady = computed(() => Boolean(resolvedClientId.value && resolvedRepo.value));
const isGithubNetworkError = computed(() => {
  const text = `${actionError.value} ${flowMessage.value}`.toLowerCase();
  const marker = t("无法连接").toLowerCase();
  return (
    text.includes(marker) ||
    text.includes("connect") ||
    text.includes("timeout") ||
    text.includes("network")
  );
});
const verifyLink = computed(
  () => flow.value?.verificationUriComplete || flow.value?.verificationUri || "",
);
function sourceLabel(source: string | undefined): string {
  if (source === "builtin") return t("项目内置");
  if (source === "env") return t("环境变量");
  if (source === "settings") return t("后台覆盖");
  return t("未配置");
}

const clientIdSourceLabel = computed(() => sourceLabel(status.value?.clientIdSource));
const repoSourceLabel = computed(() => sourceLabel(status.value?.repoSource));
const clientIdMissing = computed(() => !resolvedClientId.value);
const ownerLabel = computed(() => {
  const owner = status.value?.owner;
  return owner ? t("仓库作者：{owner}", { owner }) : "";
});

function errorText(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

watch(
  [dirty, dirtyCount],
  ([isDirty, count]) => emit("dirtyChange", isDirty, isDirty ? count : 0),
  { immediate: true },
);

function handleVisibilityChange() {
  if (!flow.value) return;
  if (document.hidden) {
    stopPoll();
    return;
  }
  void poll();
  if (flow.value) schedulePoll(flow.value.interval);
}

function handleExternalStarStatus(event: Event) {
  const detail = (event as CustomEvent<StarGateStatus | null>).detail;
  if (detail) {
    // 同步来自版本弹窗的验证状态更新。
    starStatus.value = detail;
  }
}

onMounted(() => {
  document.addEventListener("visibilitychange", handleVisibilityChange);
  window.addEventListener(STAR_STATUS_EVENT, handleExternalStarStatus);
  void load();
});

onBeforeUnmount(() => {
  document.removeEventListener("visibilitychange", handleVisibilityChange);
  window.removeEventListener(STAR_STATUS_EVENT, handleExternalStarStatus);
  stopPoll();
  emit("dirtyChange", false, 0);
});

async function load() {
  loading.value = true;
  loadError.value = "";
  try {
    const [settings, fetchedStatus] = await Promise.all([api.getSettings(), api.starStatus()]);
    commit(settings);
    setStarStatus(fetchedStatus);
    loaded.value = true;
  } catch (error) {
    loadError.value = errorText(error);
  } finally {
    loading.value = false;
  }
}

async function save() {
  if (saving.value) return;
  saving.value = true;
  saveError.value = "";
  try {
    const saved = await api.saveSettings(draft);
    commit(saved);
    const nextStatus = await api.starStatus();
    setStarStatus(nextStatus);
    emit("notify", t("已保存 Star 验证设置"), "ok");
  } catch (error) {
    saveError.value = errorText(error);
  } finally {
    saving.value = false;
  }
}

function toggleProtectedFeature(key: string) {
  const list = draft.starGate.protectedFeatures;
  const idx = list.indexOf(key);
  if (idx >= 0) {
    list.splice(idx, 1);
  } else {
    list.push(key);
  }
}

function openRepoPage() {
  if (!repoUrl.value) return;
  window.open(repoUrl.value, "_blank", "noopener,noreferrer");
}

function discardChanges() {
  reset();
  saveError.value = "";
}

function stopPoll() {
  if (pollTimer !== undefined) {
    window.clearInterval(pollTimer);
    pollTimer = undefined;
  }
}

function schedulePoll(seconds: number) {
  stopPoll();
  pollTimer = window.setInterval(() => {
    void poll();
  }, Math.max(seconds, 5) * 1000);
}

async function startVerification() {
  if (starting.value) return;
  starting.value = true;
  actionError.value = "";
  flowMessage.value = "";
  try {
    const start = await api.starDeviceStart();
    flow.value = {
      flowId: start.flowId,
      userCode: start.userCode,
      verificationUri: start.verificationUri,
      verificationUriComplete: start.verificationUriComplete,
      interval: Math.max(start.interval, 5),
      expiresAt: Date.now() + start.expiresIn * 1000,
    };
    pollPending.value = true;
    flowMessage.value = t("请在 GitHub 输入验证码 {code}", { code: start.userCode });
    schedulePoll(flow.value.interval);
  } catch (error) {
    actionError.value = errorText(error);
  } finally {
    starting.value = false;
  }
}

async function poll() {
  const current = flow.value;
  if (!current || polling) return;
  if (current.expiresAt <= Date.now()) {
    stopPoll();
    flow.value = null;
    pollPending.value = false;
    flowMessage.value = t("验证码已过期，请重新获取");
    return;
  }
  polling = true;
  try {
    const result: StarPollResult = await api.starDevicePoll(current.flowId);
    if (result.state === "complete") {
      stopPoll();
      flow.value = null;
      pollPending.value = false;
      flowMessage.value = "";
      const nextStatus = await api.starStatus();
      setStarStatus(nextStatus);
      const ok = Boolean(nextStatus.session && (nextStatus.session.starred || nextStatus.session.ownerExempt));
      emit("notify", ok ? t("GitHub Star 验证已完成") : t("已授权 GitHub 账号，请先为项目点亮 Star 后刷新"), "ok");
      return;
    }
    if (result.state === "pending") {
      flowMessage.value = result.message;
      if (result.interval && result.interval !== current.interval) {
        current.interval = result.interval;
        if (!document.hidden) schedulePoll(result.interval);
      }
      return;
    }
    stopPoll();
    flow.value = null;
    pollPending.value = false;
    flowMessage.value = result.message;
    const nextStatus = await api.starStatus().catch(() => status.value);
    setStarStatus(nextStatus);
  } catch (error) {
    // 网络抖动时保留验证码，等待下一次轮询。
    flowMessage.value = errorText(error);
  } finally {
    polling = false;
  }
}

function cancelVerification() {
  stopPoll();
  flow.value = null;
  pollPending.value = false;
  flowMessage.value = "";
}

async function refreshStatus() {
  if (refreshing.value) return;
  refreshing.value = true;
  actionError.value = "";
  try {
    const nextStatus = await api.starRefresh();
    setStarStatus(nextStatus);
    emit("notify", t("验证状态已刷新"), "ok");
  } catch (error) {
    actionError.value = errorText(error);
    const nextStatus = await api.starStatus().catch(() => status.value);
    setStarStatus(nextStatus);
  } finally {
    refreshing.value = false;
  }
}

async function resetVerification() {
  if (resetting.value) return;
  resetting.value = true;
  actionError.value = "";
  try {
    const nextStatus = await api.starReset();
    setStarStatus(nextStatus);
    cancelVerification();
    emit("notify", t("已解除 Star 验证"), "ok");
  } catch (error) {
    actionError.value = errorText(error);
  } finally {
    resetting.value = false;
  }
}

async function copyCode() {
  const code = flow.value?.userCode;
  if (!code) return;
  try {
    await navigator.clipboard.writeText(code);
    emit("notify", t("验证码已复制"), "ok");
  } catch {
    emit("notify", t("复制失败，请手动选择验证码"), "err");
  }
}

function openVerifyPage() {
  if (!verifyLink.value) return;
  window.open(verifyLink.value, "_blank", "noopener,noreferrer");
}
</script>

<template>
  <div class="st-page st-settings-page st-star-page">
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

    <UiPageLoading v-if="loading && !loaded" :label="t('正在加载 Star 验证状态…')" />

    <div
      v-else-if="loadError && !loaded"
      class="st-card flex flex-col items-center gap-3 px-5 py-14 text-center"
    >
      <p class="text-sm font-medium text-danger">
        {{ t("加载 Star 验证状态失败：{reason}", { reason: loadError }) }}
      </p>
      <UiButton variant="quiet" size="sm" @click="load">
        <RefreshCw class="h-3.5 w-3.5" />
        {{ t("重新加载") }}
      </UiButton>
    </div>

    <template v-else>
      <form id="star-form" class="st-settings-grid" @submit.prevent="save">
        <el-alert
          v-if="saveError"
          :title="t('保存设置失败：{error}', { error: saveError })"
          type="error"
          :closable="false"
          show-icon
          class="st-el-alert lg:col-span-2"
        />
        <el-alert
          v-if="actionError"
          :title="t('操作失败：{error}', { error: actionError })"
          type="error"
          :closable="false"
          show-icon
          class="st-el-alert lg:col-span-2"
        >
          <template v-if="isGithubNetworkError" #default>
            <div class="mt-2 flex flex-wrap items-center gap-2">
              <span class="text-xs">{{ t("如果实例无法直连 GitHub，可在网络设置中配置出站代理。") }}</span>
              <UiButton variant="quiet" size="sm" @click="emit('openNetwork')">
                <Network class="h-3.5 w-3.5" />
                {{ t("配置出站代理") }}
              </UiButton>
            </div>
          </template>
        </el-alert>

        <section class="st-card st-settings-section lg:col-span-2">
          <header class="st-settings-section-head">
            <div class="st-settings-head-main">
              <span class="st-head-icon st-head-icon--blue"><Github class="h-3.5 w-3.5" /></span>
              <div>
                <h3>{{ t("验证状态") }}</h3>
                <p>{{ t("验证一次即可长期使用；Star 状态每天复核一次，取消 Star 后受保护功能会重新受限。") }}</p>
              </div>
            </div>
          </header>
          <div class="st-settings-section-body">
            <div v-if="session" class="st-star-account">
              <img
                v-if="session.avatarUrl"
                class="st-star-avatar"
                :src="session.avatarUrl"
                :alt="session.login"
                loading="lazy"
                referrerpolicy="no-referrer"
              />
              <div class="st-star-account-main">
                <p class="st-star-login">
                  <a
                    :href="'https://github.com/' + session.login"
                    target="_blank"
                    rel="noopener noreferrer"
                    class="st-star-login-link"
                  >{{ session.login }}</a
                  >
                  <span v-if="session.ownerExempt" class="st-star-badge st-star-badge--owner">
                    <ShieldCheck class="h-3 w-3" />
                    {{ t("仓库作者自动豁免") }}
                  </span>
                  <span v-else-if="session.starred" class="st-star-badge st-star-badge--ok">
                    <Star class="h-3 w-3" />
                    {{ t("已 Star") }}
                  </span>
                  <span v-else class="st-star-badge st-star-badge--warn">
                    <CircleAlert class="h-3 w-3" />
                    {{ t("尚未 Star") }}
                  </span>
                </p>
                <p class="st-star-meta">
                  {{ t("验证有效期至 {time}", { time: formatFullTime(session.expiresAt) }) }}
                  <span v-if="ownerLabel" class="st-star-meta-sep">·</span>
                  <span v-if="ownerLabel">{{ ownerLabel }}</span>
                </p>
              </div>
              <div class="st-star-actions">
                <UiButton
                  v-if="!session.starred && !session.ownerExempt && repoUrl"
                  variant="primary"
                  size="sm"
                  @click="openRepoPage"
                >
                  <Star class="h-3.5 w-3.5" />
                  {{ t("去仓库点亮 Star") }}
                </UiButton>
                <UiButton
                  variant="quiet"
                  size="sm"
                  :loading="refreshing"
                  :disabled="refreshing || resetting"
                  @click="refreshStatus"
                >
                  <RefreshCw class="h-3.5 w-3.5" />
                  {{ t("刷新状态") }}
                </UiButton>
                <UiButton
                  variant="danger-quiet"
                  size="sm"
                  :loading="resetting"
                  :disabled="refreshing || resetting"
                  @click="resetVerification"
                >
                  <Unlink class="h-3.5 w-3.5" />
                  {{ t("解除验证") }}
                </UiButton>
              </div>
            </div>

            <template v-else>
              <div class="st-star-empty">
                <span class="st-star-empty-icon" aria-hidden="true"><Github /></span>
                <div>
                  <p class="st-star-empty-title">{{ t("尚未完成 GitHub Star 验证") }}</p>
                  <p class="st-star-empty-desc">
                    {{
                      t(
                        "完成验证后可证明你已为项目点亮 Star；仓库作者由 GitHub 接口自动识别并豁免，无需 Star。",
                      )
                    }}
                  </p>
                </div>
              </div>

              <div v-if="flow" class="st-star-flow">
                <p class="st-label">{{ t("设备验证码") }}</p>
                <div class="st-star-code-row">
                  <code class="st-star-code">{{ flow.userCode }}</code>
                  <UiButton variant="soft" size="sm" @click="copyCode">
                    <Copy class="h-3.5 w-3.5" />
                    {{ t("复制验证码") }}
                  </UiButton>
                </div>
                <p class="st-star-flow-hint">
                  <Loader2 v-if="pollPending" class="h-3.5 w-3.5 animate-spin" />
                  <CheckCircle2 v-else class="h-3.5 w-3.5" />
                  <span>{{ flowMessage }}</span>
                </p>
                <div class="st-star-actions">
                  <UiButton variant="primary" size="sm" :disabled="!verifyLink" @click="openVerifyPage">
                    <ExternalLink class="h-3.5 w-3.5" />
                    {{ t("打开 GitHub 验证页面") }}
                  </UiButton>
                  <UiButton variant="ghost" size="sm" @click="cancelVerification">
                    {{ t("取消验证") }}
                  </UiButton>
                </div>
              </div>

              <div v-else class="st-star-actions">
                <UiButton
                  variant="primary"
                  :loading="starting"
                  :disabled="starting || dirty || !configReady"
                  @click="startVerification"
                >
                  <Github class="h-4 w-4" />
                  {{ t("开始 GitHub 验证") }}
                </UiButton>
                <span v-if="dirty" class="st-star-action-hint">{{ t("请先保存配置后再开始验证") }}</span>
                <span v-else-if="!configReady" class="st-star-action-hint">
                  {{ t("项目尚未内置 Client ID，可通过环境变量 GITHUB_CLIENT_ID 提供") }}
                </span>
              </div>
            </template>
          </div>
        </section>

        <section class="st-card st-settings-section lg:col-span-2">
          <header class="st-settings-section-head">
            <div class="st-settings-head-main">
              <span class="st-head-icon st-head-icon--amber"><Star class="h-3.5 w-3.5" /></span>
              <div>
                <h3>{{ t("验证配置") }}</h3>
                <p>{{ t("验证使用项目自带的 GitHub 仓库与 OAuth App，自托管无需配置；OAuth App 只需开启 Device Flow。") }}</p>
              </div>
            </div>
            <div class="st-star-toggle">
              <UiSwitch v-model="draft.starGate.enabled" :label="t('启用 Star 验证')" />
              <span>{{ t("启用 Star 验证") }}</span>
            </div>
          </header>
          <div class="st-settings-section-body st-star-fields">
            <p class="st-star-note">
              {{ t("订阅地址的数据库加密（db.key + AES-256-GCM）始终默认开启，与是否启用 Star 验证无关；也可以直接用顶栏的「脱敏」按钮一键切换演示脱敏模式。") }}
            </p>

            <div class="st-star-option-row">
              <div>
                <p class="st-star-option-title">{{ t("未验证时隐藏订阅地址") }}</p>
                <p class="st-star-option-desc">
                  {{ t("开启后，只有同时启用 Star 验证且未通过验证时，日志、短链、聚合源与 URL 黑名单才会隐藏为占位地址；默认关闭。") }}
                </p>
              </div>
              <UiSwitch v-model="draft.starGate.maskSubscriptionUrls" :label="t('未验证时隐藏订阅地址')" />
            </div>

            <div class="st-star-effective">
              <div class="st-star-effective-row">
                <span class="st-star-effective-label">{{ t("项目仓库") }}</span>
                <code class="st-star-effective-value">{{ resolvedRepo || t("未配置") }}</code>
                <span class="st-star-source">{{ repoSourceLabel }}</span>
              </div>
              <div class="st-star-effective-row">
                <span class="st-star-effective-label">{{ t("OAuth App Client ID") }}</span>
                <code class="st-star-effective-value">{{ resolvedClientId || t("未配置") }}</code>
                <span class="st-star-source">{{ clientIdSourceLabel }}</span>
              </div>
            </div>

            <p v-if="clientIdMissing" class="st-star-note st-star-note--warn">
              {{ t("项目尚未内置 Client ID，可通过环境变量 GITHUB_CLIENT_ID 提供") }}
            </p>

            <p class="st-star-note">
              {{ t("默认使用项目内置的仓库与 OAuth App，自托管无需配置；仅在自建分支或私有部署时才需要填写覆盖值。") }}
            </p>

            <div class="st-field">
              <label class="st-label" for="star-client-id">{{ t("Client ID 覆盖值（可选）") }}</label>
              <el-input
                id="star-client-id"
                v-model="draft.starGate.clientId"
                class="mono"
                spellcheck="false"
                autocomplete="off"
                :placeholder="t('留空则使用项目内置值')"
                :aria-label="t('Client ID 覆盖值（可选）')"
              />
            </div>

            <div class="st-field">
              <label class="st-label" for="star-repo">{{ t("仓库覆盖值（可选）") }}</label>
              <el-input
                id="star-repo"
                v-model="draft.starGate.repo"
                class="mono"
                spellcheck="false"
                autocomplete="off"
                :placeholder="'owner/repo'"
                :aria-label="t('仓库覆盖值（可选）')"
              />
            </div>
          </div>
        </section>

        <section class="st-card st-settings-section lg:col-span-2">
          <header class="st-settings-section-head">
            <div class="st-settings-head-main">
              <span class="st-head-icon st-head-icon--green"><ShieldCheck class="h-3.5 w-3.5" /></span>
              <div>
                <h3>{{ t("受保护功能") }}</h3>
                <p>{{ t("受保护功能需要完成 Star 验证后才能使用，按功能标识登记。") }}</p>
              </div>
            </div>
          </header>
          <div class="st-settings-section-body space-y-3">
            <div class="st-star-feature-list">
              <div
                v-for="item in FEATURE_CATALOG"
                :key="item.key"
                class="st-star-option-row"
              >
                <div class="min-w-0">
                  <p class="st-star-option-title">
                    <span>{{ item.label }}</span>
                    <code class="st-star-feature-key">{{ item.key }}</code>
                  </p>
                  <p class="st-star-option-desc">{{ item.desc }}</p>
                </div>
                <UiSwitch
                  :model-value="protectedFeatures.includes(item.key)"
                  :label="item.label"
                  @update:model-value="toggleProtectedFeature(item.key)"
                />
              </div>
            </div>

            <div v-if="customProtectedFeatures.length" class="st-star-features">
              <button
                v-for="feature in customProtectedFeatures"
                :key="feature"
                type="button"
                class="st-star-feature st-star-feature--removable"
                :title="t('点击移除')"
                @click="toggleProtectedFeature(feature)"
              >
                <span>{{ feature }}</span>
                <span aria-hidden="true">×</span>
              </button>
            </div>

            <EmptyState
              v-if="!protectedFeatures.length"
              :icon="ShieldCheck"
              :title="t('当前没有受 Star 验证限制的功能')"
              :description="t('勾选后随设置保存；现阶段不会拦截任何公网订阅转换或现有后台接口。')"
            />
          </div>
        </section>
      </form>
    </template>
  </div>
</template>

<style scoped>
.st-star-page .st-settings-section-head {
  gap: 12px;
}

.st-star-toggle {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  font-size: 12.5px;
  color: var(--st-muted);
  white-space: nowrap;
}

.st-star-account {
  display: flex;
  align-items: center;
  gap: 12px;
  flex-wrap: wrap;
}

.st-star-avatar {
  width: 40px;
  height: 40px;
  border-radius: 999px;
  border: 1px solid var(--st-border);
  object-fit: cover;
  flex: none;
}

.st-star-account-main {
  min-width: 0;
  flex: 1 1 220px;
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.st-star-login {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
  font-size: 14px;
  font-weight: 600;
  color: var(--st-text);
}

.st-star-login-link {
  color: inherit;
  text-decoration: none;
}

.st-star-login-link:hover {
  text-decoration: underline;
}

.st-star-badge {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  padding: 2px 8px;
  border-radius: 999px;
  font-size: 11.5px;
  font-weight: 500;
  line-height: 18px;
  border: 1px solid transparent;
}

.st-star-badge--owner {
  color: var(--st-info, var(--st-text));
  background: color-mix(in srgb, var(--st-text) 8%, transparent);
  border-color: color-mix(in srgb, var(--st-text) 16%, transparent);
}

.st-star-badge--ok {
  color: var(--st-ok);
  background: color-mix(in srgb, var(--st-ok) 12%, transparent);
  border-color: color-mix(in srgb, var(--st-ok) 28%, transparent);
}

.st-star-badge--warn {
  color: var(--st-warn);
  background: color-mix(in srgb, var(--st-warn) 12%, transparent);
  border-color: color-mix(in srgb, var(--st-warn) 28%, transparent);
}

.st-star-meta {
  font-size: 12.5px;
  color: var(--st-muted);
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}

.st-star-meta-sep {
  opacity: 0.6;
}

.st-star-actions {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}

.st-star-action-hint {
  font-size: 12.5px;
  color: var(--st-muted);
}

.st-star-empty {
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 14px;
  border-radius: 12px;
  border: 1px dashed var(--st-border);
  background: color-mix(in srgb, var(--st-text) 3%, transparent);
}

.st-star-empty-icon {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 36px;
  height: 36px;
  flex: none;
  border-radius: 10px;
  color: var(--st-muted);
  background: color-mix(in srgb, var(--st-text) 6%, transparent);
}

.st-star-empty-icon svg {
  width: 18px;
  height: 18px;
}

.st-star-empty-title {
  font-size: 13.5px;
  font-weight: 600;
  color: var(--st-text);
}

.st-star-empty-desc {
  margin-top: 2px;
  font-size: 12.5px;
  line-height: 1.5;
  color: var(--st-muted);
}

.st-star-flow {
  margin-top: 12px;
  padding: 14px;
  border-radius: 12px;
  border: 1px solid var(--st-border);
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.st-star-code-row {
  display: flex;
  align-items: center;
  gap: 10px;
  flex-wrap: wrap;
}

.st-star-code {
  font-family: var(--st-font-mono, ui-monospace, SFMono-Regular, Menlo, monospace);
  font-size: 20px;
  letter-spacing: 0.18em;
  font-weight: 600;
  padding: 6px 12px;
  border-radius: 8px;
  background: color-mix(in srgb, var(--st-text) 6%, transparent);
}

.st-star-flow-hint {
  display: flex;
  align-items: center;
  gap: 6px;
  font-size: 12.5px;
  color: var(--st-muted);
}

.st-star-fields {
  display: flex;
  flex-direction: column;
  gap: 12px;
}

.st-star-note {
  font-size: 12.5px;
  line-height: 1.55;
  color: var(--st-muted);
}

.st-star-effective {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 12px 14px;
  border-radius: 12px;
  border: 1px solid var(--st-border);
  background: color-mix(in srgb, var(--st-text) 3%, transparent);
}

.st-star-effective-row {
  display: flex;
  align-items: center;
  gap: 10px;
  flex-wrap: wrap;
  font-size: 12.5px;
}

.st-star-effective-label {
  color: var(--st-muted);
  min-width: 96px;
}

.st-star-effective-value {
  font-family: var(--st-font-mono, ui-monospace, SFMono-Regular, Menlo, monospace);
  color: var(--st-text);
  word-break: break-all;
}

.st-star-source {
  margin-left: auto;
  padding: 1px 8px;
  border-radius: 999px;
  border: 1px solid color-mix(in srgb, var(--st-text) 16%, transparent);
  font-size: 11.5px;
  color: var(--st-muted);
  white-space: nowrap;
}

.st-star-note--warn {
  color: var(--st-warn);
}

.st-star-option-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding: 12px 14px;
  border-radius: 12px;
  border: 1px solid var(--st-border);
  background: color-mix(in srgb, var(--st-text) 2%, transparent);
}

.st-star-option-title {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 8px;
  font-size: 13px;
  font-weight: 600;
  color: var(--st-text);
}

.st-star-option-desc {
  margin-top: 2px;
  font-size: 12px;
  line-height: 1.5;
  color: var(--st-muted);
}

.st-star-feature-list {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.st-star-feature-key {
  font-family: var(--st-font-mono, ui-monospace, SFMono-Regular, Menlo, monospace);
  font-size: 11px;
  font-weight: 500;
  padding: 1px 6px;
  border-radius: 6px;
  color: var(--st-muted);
  background: color-mix(in srgb, var(--st-text) 6%, transparent);
}

.st-star-feature--removable {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  background: transparent;
  cursor: pointer;
}

.st-star-feature--removable:hover {
  border-color: var(--st-danger, #ef4444);
  color: var(--st-danger, #ef4444);
}

.st-star-features {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
}

.st-star-feature {
  font-family: var(--st-font-mono, ui-monospace, SFMono-Regular, Menlo, monospace);
  font-size: 12px;
  padding: 4px 10px;
  border-radius: 999px;
  border: 1px solid var(--st-border);
  color: var(--st-text);
}

.st-field {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.st-field-hint {
  font-size: 12px;
  color: var(--st-muted);
}

@media (max-width: 639px) {
  .st-star-toggle {
    width: 100%;
    justify-content: flex-start;
  }

  .st-star-avatar {
    width: 34px;
    height: 34px;
  }

  .st-star-code {
    font-size: 18px;
  }

  .st-star-actions :deep(.st-btn) {
    min-height: 36px;
  }
}
</style>
