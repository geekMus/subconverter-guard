<script setup lang="ts">
import { t } from "@shared/i18n";
import { Copy, ExternalLink, Loader2 } from "lucide-vue-next";
import { computed, onBeforeUnmount, ref } from "vue";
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

const starting = ref(false);
const error = ref("");
const message = ref("");
const flow = ref<Flow | null>(null);
const pulse = ref(false);
let timer: number | undefined;

const link = computed(() => flow.value?.uri || "");
const busy = computed(() => flow.value !== null && !error.value);

function stop() {
  if (timer !== undefined) {
    window.clearInterval(timer);
    timer = undefined;
  }
}

function cancel() {
  stop();
  flow.value = null;
  message.value = "";
  pulse.value = false;
}

onBeforeUnmount(stop);

async function start() {
  if (starting.value) return;
  starting.value = true;
  error.value = "";
  // 在用户手势内预开一个空白标签页，避免拿到设备码后异步打开被浏览器拦截。
  let pending: Window | null = null;
  try {
    pending = window.open("about:blank", "_blank");
  } catch {
    pending = null;
  }
  try {
    const res = await api.starDeviceStart();
    flow.value = {
      flowId: res.flowId,
      userCode: res.userCode,
      uri: res.verificationUriComplete || res.verificationUri,
      interval: Math.max(res.interval, 5),
      expiresAt: Date.now() + res.expiresIn * 1000,
    };
    message.value = t("请在 GitHub 输入验证码 {code}", { code: res.userCode });
    const target = flow.value.uri;
    let opened = false;
    if (pending && !pending.closed) {
      try {
        pending.location.href = target;
        opened = true;
      } catch {
        opened = false;
      }
    }
    // 自动打开成功后仍让按钮轻微发光，提示可以在新标签页继续。
    pulse.value = true;
    window.setTimeout(() => {
      pulse.value = false;
    }, 6000);
    if (!opened) {
      message.value = t("未能自动打开 GitHub，请点击下方按钮继续");
    }
    stop();
    timer = window.setInterval(() => {
      void poll();
    }, Math.max(res.interval, 5) * 1000);
  } catch (e) {
    if (pending && !pending.closed) pending.close();
    error.value = e instanceof Error ? e.message : String(e);
  } finally {
    starting.value = false;
  }
}

async function poll() {
  const current = flow.value;
  if (!current) return;
  if (current.expiresAt <= Date.now()) {
    cancel();
    error.value = t("验证码已过期，请重新获取");
    return;
  }
  try {
    const res = await api.starDevicePoll(current.flowId);
    if (res.state === "complete") {
      stop();
      flow.value = null;
      message.value = "";
      emit("verified");
      emit("close");
      return;
    }
    if (res.state === "pending") {
      message.value = res.message;
      return;
    }
    cancel();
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
    message.value = t("验证码已复制");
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
    <p class="st-star-panel-desc">
      {{ t("验证一次即可长期使用；Star 状态每天复核一次，取消 Star 后受保护功能会重新受限。") }}
    </p>

    <el-alert v-if="error" :title="error" type="error" :closable="false" show-icon />

    <div v-if="flow" class="st-star-flow">
      <p class="st-star-label">{{ t("设备验证码") }}</p>
      <div class="st-star-code-row">
        <code class="st-star-code">{{ flow.userCode }}</code>
        <UiButton variant="soft" size="sm" @click="copyCode">
          <Copy class="h-3.5 w-3.5" />
          {{ t("复制验证码") }}
        </UiButton>
      </div>
      <p class="st-star-hint">
        <Loader2 v-if="busy" class="h-3.5 w-3.5 animate-spin" />
        <span>{{ message }}</span>
      </p>
      <div class="st-star-actions">
        <UiButton
          variant="primary"
          size="sm"
          class="st-star-open"
          :class="{ 'is-pulse': pulse }"
          :disabled="!link"
          @click="openPage"
        >
          <ExternalLink class="h-3.5 w-3.5" />
          {{ t("打开 GitHub 验证页面") }}
        </UiButton>
        <UiButton variant="ghost" size="sm" @click="cancel">{{ t("取消验证") }}</UiButton>
      </div>
    </div>

    <div v-else class="st-star-start">
      <UiButton variant="primary" size="sm" :loading="starting" :disabled="starting" @click="start">
        {{ t("开始 GitHub 验证") }}
      </UiButton>
    </div>
  </div>
</template>

<style scoped>
.st-star-panel {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 2px;
}

.st-star-panel-desc {
  font-size: 12.5px;
  line-height: 1.55;
  color: var(--st-muted);
}

.st-star-label {
  font-size: 12.5px;
  color: var(--st-muted);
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

.st-star-hint {
  display: flex;
  align-items: center;
  gap: 6px;
  font-size: 12.5px;
  color: var(--st-muted);
}

.st-star-actions,
.st-star-start {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}

.st-star-open.is-pulse {
  animation: st-star-pulse 1.8s ease-out 3;
}

@keyframes st-star-pulse {
  0% {
    box-shadow: 0 0 0 0 color-mix(in srgb, var(--st-accent, #38bdf8) 55%, transparent);
  }
  100% {
    box-shadow: 0 0 0 14px transparent;
  }
}
</style>
