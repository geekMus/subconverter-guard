<script setup lang="ts">
import { t } from "@shared/i18n";
import { Copy, ExternalLink, Loader2 } from "lucide-vue-next";
import { computed, onBeforeUnmount, ref, watch } from "vue";
import { api } from "../api";
import UiButton from "./ui/UiButton.vue";
import UiDialog from "./ui/UiDialog.vue";

const props = defineProps<{ open: boolean }>();
const emit = defineEmits<{
  "update:open": [open: boolean];
  verified: [];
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
}

watch(
  () => props.open,
  (open) => {
    if (!open) cancel();
  },
);

onBeforeUnmount(stop);

async function start() {
  if (starting.value) return;
  starting.value = true;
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
    message.value = t("请在 GitHub 输入验证码 {code}", { code: res.userCode });
    stop();
    timer = window.setInterval(() => {
      void poll();
    }, Math.max(res.interval, 5) * 1000);
  } catch (e) {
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
      emit("update:open", false);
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
  <UiDialog
    :open="open"
    :title="t('GitHub Star 验证')"
    :description="t('验证一次即可长期使用；Star 状态每天复核一次，取消 Star 后受保护功能会重新受限。')"
    size="sm"
    @update:open="emit('update:open', $event)"
  >
    <el-alert v-if="error" :title="error" type="error" :closable="false" show-icon />

    <div v-if="flow" class="st-verify-flow">
      <p class="st-verify-label">{{ t("设备验证码") }}</p>
      <div class="st-verify-code-row">
        <code class="st-verify-code">{{ flow.userCode }}</code>
        <UiButton variant="soft" size="sm" @click="copyCode">
          <Copy class="h-3.5 w-3.5" />
          {{ t("复制验证码") }}
        </UiButton>
      </div>
      <p class="st-verify-hint">
        <Loader2 v-if="busy" class="h-3.5 w-3.5 animate-spin" />
        <span>{{ message }}</span>
      </p>
      <div class="st-verify-actions">
        <UiButton variant="primary" size="sm" :disabled="!link" @click="openPage">
          <ExternalLink class="h-3.5 w-3.5" />
          {{ t("打开 GitHub 验证页面") }}
        </UiButton>
        <UiButton variant="ghost" size="sm" @click="cancel">{{ t("取消验证") }}</UiButton>
      </div>
    </div>

    <div v-else class="st-verify-start">
      <p class="st-verify-desc">{{ t("点击开始后，在 GitHub 输入页面给出的验证码即可完成授权。") }}</p>
      <UiButton variant="primary" size="sm" :loading="starting" :disabled="starting" @click="start">
        {{ t("开始 GitHub 验证") }}
      </UiButton>
    </div>

    <template #footer>
      <UiButton variant="quiet" size="sm" @click="emit('update:open', false)">{{ t("关闭") }}</UiButton>
    </template>
  </UiDialog>
</template>

<style scoped>
.st-verify-flow,
.st-verify-start {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.st-verify-label {
  font-size: 12.5px;
  color: var(--st-muted);
}

.st-verify-code-row {
  display: flex;
  align-items: center;
  gap: 10px;
  flex-wrap: wrap;
}

.st-verify-code {
  font-family: var(--st-font-mono, ui-monospace, SFMono-Regular, Menlo, monospace);
  font-size: 20px;
  letter-spacing: 0.18em;
  font-weight: 600;
  padding: 6px 12px;
  border-radius: 8px;
  background: color-mix(in srgb, var(--st-text) 6%, transparent);
}

.st-verify-hint {
  display: flex;
  align-items: center;
  gap: 6px;
  font-size: 12.5px;
  color: var(--st-muted);
}

.st-verify-actions {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}

.st-verify-desc {
  font-size: 12.5px;
  line-height: 1.55;
  color: var(--st-muted);
}
</style>
