<script setup lang="ts">
import { t } from "@shared/i18n";
import type { StarSessionView } from "@shared/types";
import { CheckCircle2, Copy, ExternalLink, Loader2, Network, RefreshCw, Star } from "lucide-vue-next";
import { computed, onBeforeUnmount, onMounted, ref } from "vue";
import { api } from "../api";
import { copyToClipboard } from "../clipboard";
import { useCopyFeedback } from "../composables/useCopyFeedback";
import { useStarStatus } from "../composables/useStarStatus";
import UiButton from "./ui/UiButton.vue";

const props = defineProps<{
  repo?: string;
}>();

const emit = defineEmits<{
  verified: [];
  close: [];
  openNetwork: [];
  notify: [msg: string, tone?: "ok" | "err"];
}>();

interface Flow {
  flowId: string;
  userCode: string;
  uri: string;
  interval: number;
  expiresAt: number;
}

const { setStarStatus } = useStarStatus();

const error = ref("");
const message = ref("");
const flow = ref<Flow | null>(null);
const pendingSession = ref<StarSessionView | null>(null);
const checking = ref(false);
const CODE_COPY_KEY = "star-device-code";
const { isCopied, markCopied } = useCopyFeedback();
const copied = computed(() => isCopied(CODE_COPY_KEY));
let timer: number | undefined;
let polling = false;

const link = computed(() => flow.value?.uri || "");
const repoUrl = computed(() => {
  const repo = (props.repo || "geekMus/subgate").trim();
  return repo ? `https://github.com/${repo}` : "https://github.com/geekMus/subgate";
});
const isGithubNetworkError = computed(() => {
  const text = `${error.value} ${message.value}`.toLowerCase();
  const marker = t("无法连接").toLowerCase();
  return (
    text.includes(marker) ||
    text.includes("connect") ||
    text.includes("timeout") ||
    text.includes("network")
  );
});

function stop() {
  if (timer !== undefined) {
    window.clearInterval(timer);
    timer = undefined;
  }
}

function schedule(seconds: number) {
  stop();
  const safeSec = Math.max(seconds, 5);
  timer = window.setInterval(() => {
    void poll();
  }, safeSec * 1000);
}

function handleVisibilityChange() {
  if (!flow.value) return;
  if (document.hidden) {
    stop();
    return;
  }
  void poll();
  if (flow.value) schedule(flow.value.interval);
}

onBeforeUnmount(() => {
  document.removeEventListener("visibilitychange", handleVisibilityChange);
  stop();
});

// 打开弹窗即开始请求设备码，不再需要额外的确认步骤。
onMounted(() => {
  document.addEventListener("visibilitychange", handleVisibilityChange);
  void start();
});

async function start() {
  error.value = "";
  pendingSession.value = null;
  try {
    const res = await api.starDeviceStart();
    flow.value = {
      flowId: res.flowId,
      userCode: res.userCode,
      uri: res.verificationUriComplete || res.verificationUri,
      interval: Math.max(res.interval, 5),
      expiresAt: Date.now() + res.expiresIn * 1000,
    };
    message.value = t("在 GitHub 输入下方验证码完成授权");
    if (!document.hidden) schedule(flow.value.interval);
  } catch (e) {
    error.value = e instanceof Error ? e.message : String(e);
  }
}

async function poll() {
  const current = flow.value;
  if (!current || polling) return;
  if (current.expiresAt <= Date.now()) {
    stop();
    flow.value = null;
    error.value = t("验证码已过期，请重新获取");
    return;
  }
  polling = true;
  try {
    const res = await api.starDevicePoll(current.flowId);
    if (res.state === "complete") {
      stop();
      flow.value = null;
      const nextStatus = await api.starStatus().catch(() => null);
      if (nextStatus) setStarStatus(nextStatus);
      const session = res.session ?? nextStatus?.session ?? null;
      if (session && !session.starred && !session.ownerExempt) {
        // 授权成功但尚未点亮 Star：留在弹窗内引导去仓库点 Star 并复核。
        pendingSession.value = session;
        message.value = t("已完成 GitHub 授权，但尚未检测到 Star。");
        emit("verified");
        return;
      }
      emit("verified");
      emit("close");
      return;
    }
    if (res.state === "pending") {
      message.value = res.message || t("在 GitHub 输入下方验证码完成授权");
      if (res.interval && res.interval !== current.interval) {
        current.interval = res.interval;
        if (!document.hidden) schedule(current.interval);
      }
      return;
    }
    stop();
    flow.value = null;
    error.value = res.message;
  } catch (e) {
    message.value = e instanceof Error ? e.message : String(e);
  } finally {
    polling = false;
  }
}

async function recheckStarred() {
  if (checking.value) return;
  checking.value = true;
  error.value = "";
  try {
    const nextStatus = await api.starRefresh();
    setStarStatus(nextStatus);
    const session = nextStatus.session;
    if (session && (session.starred || session.ownerExempt)) {
      emit("verified");
      emit("close");
      return;
    }
    pendingSession.value = session;
    message.value = t("仍未检测到 Star，请在仓库页面点击 Star 后再试。");
  } catch (e) {
    error.value = e instanceof Error ? e.message : String(e);
  } finally {
    checking.value = false;
  }
}

async function copyCode() {
  const code = flow.value?.userCode;
  if (!code) return;
  try {
    await copyToClipboard(code);
    markCopied(CODE_COPY_KEY);
    emit("notify", t("验证码已复制"), "ok");
  } catch {
    emit("notify", t("复制失败，请手动选择验证码"), "err");
  }
}

function openPage() {
  if (!link.value) return;
  window.open(link.value, "_blank", "noopener,noreferrer");
}

function openRepo() {
  window.open(repoUrl.value, "_blank", "noopener,noreferrer");
}
</script>

<template>
  <div class="st-star-panel">
    <template v-if="error">
      <el-alert :title="error" type="error" :closable="false" show-icon />
      <p v-if="isGithubNetworkError" class="st-star-network-tip">
        {{ t("如果实例无法直连 GitHub，可在网络设置中配置出站代理。") }}
      </p>
      <div class="st-star-actions st-star-actions--wrap">
        <UiButton variant="primary" size="sm" @click="start">
          <RefreshCw class="h-3.5 w-3.5" />
          {{ t("重新获取验证码") }}
        </UiButton>
        <UiButton v-if="isGithubNetworkError" variant="quiet" size="sm" @click="emit('openNetwork')">
          <Network class="h-3.5 w-3.5" />
          {{ t("配置出站代理") }}
        </UiButton>
      </div>
    </template>

    <template v-else-if="pendingSession">
      <div class="st-star-pending">
        <img
          v-if="pendingSession.avatarUrl"
          :src="pendingSession.avatarUrl"
          :alt="pendingSession.login"
          class="st-star-pending-avatar"
          referrerpolicy="no-referrer"
        />
        <p class="st-star-pending-title">{{ t("已完成授权：@{login}", { login: pendingSession.login }) }}</p>
        <p class="st-star-eyebrow">{{ message }}</p>
      </div>
      <div class="st-star-actions st-star-actions--wrap">
        <UiButton variant="primary" @click="openRepo">
          <Star class="h-4 w-4" />
          {{ t("去仓库点亮 Star") }}
        </UiButton>
        <UiButton variant="quiet" :loading="checking" @click="recheckStarred">
          <RefreshCw class="h-3.5 w-3.5" />
          {{ t("我已点亮，重新检查") }}
        </UiButton>
      </div>
    </template>

    <template v-else-if="flow">
      <p class="st-star-eyebrow">{{ t("在 GitHub 输入下方验证码完成授权") }}</p>

      <button
        type="button"
        class="st-star-code-card"
        :class="{ 'is-copied': copied }"
        :aria-label="copied ? t('验证码已复制') : t('复制验证码')"
        @click="copyCode"
      >
        <span class="st-star-code">{{ flow.userCode }}</span>
        <span class="st-star-code-hint" :class="{ 'is-copied': copied }">
          <CheckCircle2 v-if="copied" class="h-3.5 w-3.5" />
          <Copy v-else class="h-3.5 w-3.5" />
          {{ copied ? t("验证码已复制") : t("复制验证码") }}
        </span>
      </button>

      <div class="st-star-actions">
        <UiButton
          variant="primary"
          class="st-star-open"
          :disabled="!link"
          @click="openPage"
        >
          <ExternalLink class="h-4 w-4" />
          {{ t("打开 GitHub 验证页面") }}
        </UiButton>
      </div>

      <p class="st-star-hint">
        <Loader2 class="h-3.5 w-3.5 animate-spin" />
        <span>{{ message }}</span>
      </p>
      <div v-if="isGithubNetworkError" class="st-star-actions">
        <UiButton variant="quiet" size="sm" @click="emit('openNetwork')">
          <Network class="h-3.5 w-3.5" />
          {{ t("配置出站代理") }}
        </UiButton>
      </div>
    </template>

    <div v-else class="st-star-loading">
      <Loader2 class="h-4 w-4 animate-spin" />
      <span>{{ t("正在获取验证码…") }}</span>
    </div>
  </div>
</template>

<style scoped>
.st-star-panel {
  display: flex;
  flex-direction: column;
  gap: 14px;
  animation: st-star-in 0.28s ease-out both;
}

.st-star-eyebrow {
  font-size: 13px;
  line-height: 1.5;
  color: var(--st-muted);
  text-align: center;
}

.st-star-network-tip {
  font-size: 12.5px;
  line-height: 1.5;
  color: var(--st-muted);
  text-align: center;
}

.st-star-pending {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 8px;
  padding: 14px 12px;
  border-radius: 12px;
  border: 1px dashed var(--st-border);
  background: color-mix(in srgb, var(--st-text) 3%, transparent);
}

.st-star-pending-avatar {
  width: 44px;
  height: 44px;
  border-radius: 999px;
  border: 1px solid var(--st-border);
  object-fit: cover;
}

.st-star-pending-title {
  font-size: 14px;
  font-weight: 600;
  color: var(--st-text);
}

/* 验证码卡片：整块可点击复制，视觉上是弹窗的主体 */
.st-star-code-card {
  position: relative;
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 10px;
  width: 100%;
  padding: 22px 16px 16px;
  border: 1px dashed color-mix(in srgb, var(--st-accent, #38bdf8) 45%, transparent);
  border-radius: 14px;
  background:
    radial-gradient(120% 120% at 50% 0%, color-mix(in srgb, var(--st-accent, #38bdf8) 14%, transparent), transparent 70%),
    color-mix(in srgb, var(--st-text) 4%, transparent);
  cursor: pointer;
  transition: border-color 0.18s ease, transform 0.18s ease, box-shadow 0.18s ease;
  animation: st-star-pop 0.32s cubic-bezier(0.22, 1, 0.36, 1) both;
}

.st-star-code-card:hover {
  border-color: color-mix(in srgb, var(--st-accent, #38bdf8) 70%, transparent);
  transform: translateY(-1px);
  box-shadow: 0 10px 28px -18px color-mix(in srgb, var(--st-accent, #38bdf8) 70%, transparent);
}

.st-star-code-card.is-copied {
  border-color: color-mix(in srgb, var(--st-ok, #22c55e) 58%, transparent);
  background:
    radial-gradient(120% 120% at 50% 0%, color-mix(in srgb, var(--st-ok, #22c55e) 14%, transparent), transparent 70%),
    color-mix(in srgb, var(--st-ok, #22c55e) 5%, transparent);
}

.st-star-code-card:focus-visible {
  outline: 2px solid color-mix(in srgb, var(--st-accent, #38bdf8) 60%, transparent);
  outline-offset: 2px;
}

.st-star-code {
  font-family: var(--st-font-mono, ui-monospace, SFMono-Regular, Menlo, monospace);
  font-size: 30px;
  font-weight: 600;
  letter-spacing: 0.22em;
  line-height: 1.1;
  color: var(--st-text);
  text-indent: 0.22em;
  -webkit-user-select: text;
  user-select: text;
}

.st-star-code-hint {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  font-size: 12px;
  color: var(--st-muted);
  transition: color 0.18s ease;
}

.st-star-code-hint.is-copied {
  color: var(--st-ok, #22c55e);
}

.st-star-actions {
  display: flex;
  justify-content: center;
  gap: 8px;
}

.st-star-actions--wrap {
  flex-wrap: wrap;
}

.st-star-actions :deep(.st-btn) {
  min-width: 160px;
  justify-content: center;
}

.st-star-hint {
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 6px;
  font-size: 12.5px;
  color: var(--st-muted);
  min-height: 18px;
  text-align: center;
}

.st-star-loading {
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 8px;
  padding: 26px 0;
  font-size: 13px;
  color: var(--st-muted);
}

@keyframes st-star-in {
  from {
    opacity: 0;
    transform: translateY(4px);
  }
  to {
    opacity: 1;
    transform: translateY(0);
  }
}

@keyframes st-star-pop {
  from {
    opacity: 0;
    transform: scale(0.96);
  }
  to {
    opacity: 1;
    transform: scale(1);
  }
}

@media (prefers-reduced-motion: reduce) {
  .st-star-panel,
  .st-star-code-card {
    animation: none;
  }
}

@media (max-width: 639px) {
  .st-star-code {
    font-size: 26px;
    letter-spacing: 0.18em;
  }

  .st-star-actions :deep(.st-btn) {
    min-width: 0;
    min-height: 36px;
    width: 100%;
  }
}
</style>
