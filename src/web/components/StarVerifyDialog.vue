<script setup lang="ts">
import { t } from "@shared/i18n";
import { CheckCircle2, Copy, ExternalLink, Loader2 } from "lucide-vue-next";
import { computed, onBeforeUnmount, onMounted, ref } from "vue";
import { api } from "../api";
import UiButton from "./ui/UiButton.vue";

const emit = defineEmits<{
  verified: [];
  close: [];
}>();

interface Flow {
  flowId: string;
  userCode: string;
  uri: string;
  interval: number;
  expiresAt: number;
}

const error = ref("");
const message = ref("");
const flow = ref<Flow | null>(null);
const copied = ref(false);
let timer: number | undefined;
let copiedTimer: number | undefined;

const link = computed(() => flow.value?.uri || "");

function stop() {
  if (timer !== undefined) {
    window.clearInterval(timer);
    timer = undefined;
  }
}

onBeforeUnmount(() => {
  stop();
  if (copiedTimer !== undefined) window.clearTimeout(copiedTimer);
});

// 打开弹窗即开始请求设备码，不再需要额外的确认步骤。
onMounted(() => {
  void start();
});

async function start() {
  error.value = "";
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
    stop();
    timer = window.setInterval(() => {
      void poll();
    }, Math.max(res.interval, 5) * 1000);
  } catch (e) {
    error.value = e instanceof Error ? e.message : String(e);
  }
}

async function poll() {
  const current = flow.value;
  if (!current) return;
  if (current.expiresAt <= Date.now()) {
    stop();
    error.value = t("验证码已过期，请重新获取");
    return;
  }
  try {
    const res = await api.starDevicePoll(current.flowId);
    if (res.state === "complete") {
      stop();
      flow.value = null;
      emit("verified");
      emit("close");
      return;
    }
    if (res.state === "pending") {
      message.value = res.message || t("在 GitHub 输入下方验证码完成授权");
      return;
    }
    stop();
    error.value = res.message;
  } catch (e) {
    message.value = e instanceof Error ? e.message : String(e);
  }
}

async function copyCode() {
  const code = flow.value?.userCode;
  if (!code) return;
  try {
    await navigator.clipboard.writeText(code);
    copied.value = true;
    if (copiedTimer !== undefined) window.clearTimeout(copiedTimer);
    copiedTimer = window.setTimeout(() => {
      copied.value = false;
    }, 2000);
  } catch {
    // 复制失败时保留验证码供手动选择。
  }
}

function openPage() {
  if (!link.value) return;
  window.open(link.value, "_blank", "noopener,noreferrer");
}
</script>

<template>
  <div class="st-star-panel">
    <el-alert v-if="error" :title="error" type="error" :closable="false" show-icon />

    <template v-else-if="flow">
      <p class="st-star-eyebrow">{{ t("在 GitHub 输入下方验证码完成授权") }}</p>

      <button type="button" class="st-star-code-card" :aria-label="t('复制验证码')" @click="copyCode">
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
}

.st-star-actions :deep(.st-btn) {
  min-width: 220px;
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
    width: 100%;
  }
}
</style>
