<script setup lang="ts">
import { t } from "@shared/i18n";
import type { BlacklistType, RequestLogRecord } from "@shared/types";
import { RefreshCw, ShieldBan } from "lucide-vue-next";
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { api } from "../api";
import { STAR_STATUS_EVENT, URL_MASK_EVENT } from "../composables/useStarStatus";
import { formatFullTime } from "../format";
import { ensureIpGeo } from "../ipGeo";
import RequestLogDetail from "./RequestLogDetail.vue";
import UiButton from "./ui/UiButton.vue";
import UiDialog from "./ui/UiDialog.vue";

const props = defineProps<{
  open: boolean;
  logId?: number | null;
  log?: RequestLogRecord | null;
}>();

const emit = defineEmits<{
  "update:open": [open: boolean];
  quickBan: [payload: { type: BlacklistType; pattern: string; reason: string }];
  notify: [msg: string, tone?: "ok" | "err"];
  closed: [];
}>();

const currentLog = ref<RequestLogRecord | null>(null);
const loading = ref(false);
const error = ref("");
let loadSeq = 0;

watch(
  () => [props.open, props.log, props.logId] as const,
  async ([open, initialLog, logId]) => {
    if (!open) {
      loadSeq += 1;
      return;
    }
    error.value = "";
    if (initialLog) {
      currentLog.value = initialLog;
      loading.value = false;
      void ensureIpGeo([initialLog.clientIp]);
      return;
    }
    currentLog.value = null;
    if (logId === null || logId === undefined) {
      loading.value = false;
      return;
    }
    const seq = ++loadSeq;
    loading.value = true;
    try {
      const log = await api.logDetail(logId);
      if (seq !== loadSeq) return;
      currentLog.value = log;
      void ensureIpGeo([log.clientIp]);
    } catch (err) {
      if (seq !== loadSeq) return;
      error.value = t("加载请求详情失败：{error}", {
        error: err instanceof Error ? err.message : t("未知错误"),
      });
    } finally {
      if (seq === loadSeq) loading.value = false;
    }
  },
  { immediate: true },
);

const displayTitle = computed(() => {
  const id = currentLog.value?.id ?? props.logId;
  return id !== null && id !== undefined ? t("请求详情 #{id}", { id }) : t("请求详情");
});
const displayDescription = computed(() => (currentLog.value ? formatFullTime(currentLog.value.ts) : undefined));

function onClosed() {
  if (props.open) return;
  loadSeq += 1;
  currentLog.value = null;
  loading.value = false;
  error.value = "";
  emit("closed");
}

async function handleMaskRefresh() {
  if (!props.open) return;
  const id = currentLog.value?.id ?? props.logId;
  if (id === null || id === undefined) return;
  const seq = ++loadSeq;
  try {
    const log = await api.logDetail(id);
    if (seq !== loadSeq || !props.open) return;
    currentLog.value = log;
    void ensureIpGeo([log.clientIp]);
  } catch {
    // 保留当前详情视图，避免刷新偶发失败清空界面。
  }
}

onMounted(() => {
  window.addEventListener(STAR_STATUS_EVENT, handleMaskRefresh);
  window.addEventListener(URL_MASK_EVENT, handleMaskRefresh);
});

onBeforeUnmount(() => {
  window.removeEventListener(STAR_STATUS_EVENT, handleMaskRefresh);
  window.removeEventListener(URL_MASK_EVENT, handleMaskRefresh);
});
</script>

<template>
  <UiDialog
    :open="open"
    size="xl"
    :title="displayTitle"
    :description="displayDescription"
    @update:open="emit('update:open', $event)"
    @closed="onClosed"
  >
    <div v-if="loading" class="flex items-center gap-2 text-xs text-ink-3">
      <el-icon class="is-loading"><RefreshCw class="h-3.5 w-3.5" /></el-icon>
      {{ t("正在加载请求详情...") }}
    </div>
    <div v-else-if="error" class="rounded-field border border-line bg-soft px-3 py-2 text-xs text-danger">
      {{ error }}
    </div>
    <RequestLogDetail
      v-else-if="currentLog"
      :log="currentLog"
      @quick-ban="emit('quickBan', $event)"
      @notify="(msg, tone) => emit('notify', msg, tone)"
    />
    <template #footer>
      <UiButton
        v-if="currentLog"
        variant="danger-quiet"
        size="sm"
        :title="t('将客户端 IP 加入黑名单')"
        @click="
          currentLog &&
            emit('quickBan', {
              type: 'ip',
              pattern: currentLog.clientIp,
              reason: t('来自日志 #{id}', { id: currentLog.id }),
            })
        "
      >
        <ShieldBan class="h-3.5 w-3.5" />
        {{ t("封禁该 IP") }}
      </UiButton>
      <span v-if="currentLog" class="st-dialog-foot-divider" aria-hidden="true"></span>
      <UiButton variant="quiet" size="sm" @click="emit('update:open', false)">{{ t("关闭") }}</UiButton>
    </template>
  </UiDialog>
</template>
