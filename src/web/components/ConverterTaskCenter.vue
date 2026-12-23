<script setup lang="ts">
import { t } from "@shared/i18n";
import type { ConverterTaskDetail, ConverterTaskSummary } from "@shared/types";
import { Check, CheckCircle2, CircleX, Copy, FileText, RefreshCw } from "lucide-vue-next";
import { computed, nextTick, onBeforeUnmount, ref, watch } from "vue";
import { copyToClipboard } from "../clipboard";
import { useCopyFeedback } from "../composables/useCopyFeedback";
import {
  converterTaskActionLabel,
  converterTaskStatusClass,
  converterTaskStatusLabel,
  formatTaskDuration,
  isConverterTaskActive,
} from "../converterTasks";
import { formatClock, formatTime } from "../format";
import UiButton from "./ui/UiButton.vue";
import UiDialog from "./ui/UiDialog.vue";

const props = withDefaults(
  defineProps<{
    open: boolean;
    tasks: ConverterTaskSummary[];
    activeCount: number;
    selectedId: number | null;
    detail: ConverterTaskDetail | null;
    detailLoading?: boolean;
  }>(),
  { detailLoading: false },
);

const emit = defineEmits<{
  "update:open": [open: boolean];
  select: [id: number];
  refresh: [];
  notify: [msg: string, tone?: "ok" | "err"];
}>();

const { isCopied, markCopied } = useCopyFeedback();
const logsCopyKey = computed(() => `converter-task:${props.detail?.id ?? "none"}:logs`);

const now = ref(Date.now());
const autoScroll = ref(true);
const logBody = ref<HTMLElement | null>(null);
let tickTimer: number | null = null;

const detailActive = computed(() => isConverterTaskActive(props.detail));
const elapsedText = computed(() => {
  const task = props.detail;
  if (!task) return "";
  const start = task.startedAt ?? task.createdAt;
  const end = task.finishedAt ?? now.value;
  return formatTaskDuration(end - start);
});
const statusPillClass = computed(() => {
  const status = props.detail?.status;
  if (status === "success") return "st-pill--ok";
  if (status === "error") return "st-pill--danger";
  if (status === "queued") return "st-pill--warn";
  return "st-pill--accent";
});

function stopTick() {
  if (tickTimer !== null) {
    window.clearInterval(tickTimer);
    tickTimer = null;
  }
}

function startTick() {
  stopTick();
  now.value = Date.now();
  tickTimer = window.setInterval(() => {
    now.value = Date.now();
  }, 1000);
}

watch(
  () => props.open,
  (open) => {
    if (open) startTick();
    else stopTick();
  },
  { immediate: true },
);

watch(
  () => props.selectedId,
  () => {
    autoScroll.value = true;
  },
);

watch(
  () => [props.detail?.id, props.detail?.logs.length, props.open],
  async () => {
    if (!props.open || !autoScroll.value) return;
    await nextTick();
    const el = logBody.value;
    if (el) el.scrollTop = el.scrollHeight;
  },
);

onBeforeUnmount(stopTick);

function onLogScroll() {
  const el = logBody.value;
  if (!el || !autoScroll.value) return;
  if (el.scrollHeight - el.scrollTop - el.clientHeight > 32) autoScroll.value = false;
}

function toggleAutoScroll() {
  autoScroll.value = !autoScroll.value;
  if (autoScroll.value) {
    void nextTick(() => {
      const el = logBody.value;
      if (el) el.scrollTop = el.scrollHeight;
    });
  }
}

async function copyLogs() {
  if (!props.detail?.logs.length) return;
  const text = props.detail.logs
    .map((line) => formatTime(line.at) + " " + line.text)
    .join("\n");
  try {
    await copyToClipboard(text);
    markCopied(logsCopyKey.value);
    emit("notify", t("操作日志已复制到剪贴板"), "ok");
  } catch {
    emit("notify", t("复制失败，请手动复制"), "err");
  }
}
</script>

<template>
  <UiDialog
    :open="open"
    :title="t('操作记录')"
    :description="t('查看转换器安装、卸载、更新等操作的实时进度与日志输出；关闭后任务仍会在后台继续执行')"
    size="xl"
    @update:open="emit('update:open', $event)"
  >
    <div class="st-task-center">
      <aside class="st-task-sidebar">
        <div class="st-task-sidebar-head">
          <span class="st-task-sidebar-title">{{ t("最近操作") }}</span>
          <span class="st-task-sidebar-count">
            {{ activeCount > 0 ? t("{count} 个进行中", { count: activeCount }) : t("{count} 条记录", { count: tasks.length }) }}
          </span>
        </div>
        <div v-if="tasks.length === 0" class="st-task-list-empty">
          <FileText class="h-5 w-5" />
          <p>{{ t("暂无操作记录") }}</p>
          <p>{{ t("安装转换器或执行启动、更新、卸载等操作后，会在这里显示进度与日志。") }}</p>
        </div>
        <div v-else class="st-task-list" role="listbox" :aria-label="t('操作记录列表')">
          <el-button
            v-for="task in tasks"
            :key="task.id"
            native-type="button"
            text
            role="option"
            class="st-task-item"
            :class="{ 'is-active': task.id === selectedId }"
            :aria-selected="task.id === selectedId"
            @click="emit('select', task.id)"
          >
            <span class="st-task-item-icon" :class="converterTaskStatusClass(task.status)">
              <RefreshCw v-if="isConverterTaskActive(task)" class="h-3.5 w-3.5 animate-spin" />
              <CheckCircle2 v-else-if="task.status === 'success'" class="h-3.5 w-3.5" />
              <CircleX v-else class="h-3.5 w-3.5" />
            </span>
            <span class="st-task-item-content">
              <span class="st-task-item-head">
                <span class="st-task-item-action">{{ converterTaskActionLabel(task.action) }}</span>
                <span class="st-task-item-time">{{ formatClock(task.createdAt) }}</span>
              </span>
              <span class="st-task-item-name">{{ task.instanceName }}</span>
              <span class="st-task-item-meta">
                <span :class="converterTaskStatusClass(task.status)">
                  {{ converterTaskStatusLabel(task.status) }}
                </span>
                <template v-if="task.stageLabel && task.stageLabel !== converterTaskStatusLabel(task.status)">
                  · {{ task.stageLabel }}
                </template>
              </span>
            </span>
          </el-button>
        </div>
      </aside>

      <section class="st-task-detail">
        <div v-if="!detail && detailLoading" class="st-task-detail-empty">
          <RefreshCw class="h-4 w-4 animate-spin" />
          <p>{{ t("正在加载操作详情...") }}</p>
        </div>
        <div v-else-if="!detail" class="st-task-detail-empty">
          <FileText class="h-5 w-5" />
          <p>{{ t("从左侧选择一条操作记录查看进度与日志") }}</p>
        </div>
        <template v-else>
          <header class="st-task-detail-head">
            <div class="st-task-detail-title-row">
              <div class="st-task-detail-main">
                <span class="st-task-detail-icon" :class="converterTaskStatusClass(detail.status)">
                  <RefreshCw v-if="detailActive" class="h-4 w-4 animate-spin" />
                  <CheckCircle2 v-else-if="detail.status === 'success'" class="h-4 w-4" />
                  <CircleX v-else class="h-4 w-4" />
                </span>
                <div class="min-w-0">
                  <h3 class="st-task-detail-title">
                    {{ converterTaskActionLabel(detail.action) }} · {{ detail.instanceName }}
                  </h3>
                  <p class="st-task-detail-sub">
                    <span class="st-task-stage">{{ detail.stageLabel }}</span>
                    <span v-if="detail.message"> · {{ detail.message }}</span>
                  </p>
                </div>
              </div>
              <div class="st-task-detail-meta">
                <el-tag class="st-pill st-pill--dot" :class="statusPillClass">
                  {{ converterTaskStatusLabel(detail.status) }}
                </el-tag>
                <span class="st-task-elapsed">{{ t("耗时 {duration}", { duration: elapsedText }) }}</span>
              </div>
            </div>
            <div v-if="detailActive" class="st-task-progress" aria-hidden="true">
              <span class="st-task-progress-bar" />
            </div>
            <p v-if="detail.error" class="st-task-error">{{ detail.error }}</p>
          </header>

          <div class="st-task-console">
            <div class="st-task-console-head">
              <span class="st-task-console-title">
                <FileText class="h-3.5 w-3.5" />
                {{ t("实时日志") }}
                <span class="st-task-log-count">{{ t("{count} 行", { count: detail.logs.length }) }}</span>
              </span>
              <span class="st-task-console-actions">
                <el-button
                  native-type="button"
                  text
                  class="st-task-console-btn"
                  :class="{ 'is-on': autoScroll }"
                  :aria-pressed="autoScroll"
                  @click="toggleAutoScroll"
                >
                  {{ t("自动滚动") }}
                </el-button>
                <el-button
                  native-type="button"
                  text
                  class="st-task-console-btn"
                  :class="{ 'is-copied': isCopied(logsCopyKey) }"
                  :title="isCopied(logsCopyKey) ? t('已复制日志') : t('复制日志')"
                  :aria-label="isCopied(logsCopyKey) ? t('已复制日志') : t('复制日志')"
                  :disabled="detail.logs.length === 0"
                  @click="copyLogs"
                >
                  <Check v-if="isCopied(logsCopyKey)" class="h-3 w-3" />
                  <Copy v-else class="h-3 w-3" />
                  {{ isCopied(logsCopyKey) ? t("已复制") : t("复制日志") }}
                </el-button>
              </span>
            </div>
            <div
              ref="logBody"
              class="st-task-console-body"
              role="log"
              aria-live="polite"
              @scroll.passive="onLogScroll"
            >
              <p v-if="detail.logs.length === 0" class="st-task-console-empty">{{ t("等待日志输出...") }}</p>
              <div
                v-for="(line, index) in detail.logs"
                :key="index"
                class="st-task-log-line"
                :class="'st-task-log-' + line.level"
              >
                <span class="st-task-log-time">{{ formatClock(line.at) }}</span>
                <span class="st-task-log-text">{{ line.text }}</span>
              </div>
            </div>
          </div>

          <footer class="st-task-detail-foot">
            <span class="mono">{{ t("任务 #{id}", { id: detail.id }) }}</span>
            <span>{{ t("创建于 {time}", { time: formatTime(detail.createdAt) }) }}</span>
            <span v-if="detail.finishedAt">{{ t("结束于 {time}", { time: formatTime(detail.finishedAt) }) }}</span>
            <span v-else-if="detail.startedAt">{{ t("开始于 {time}", { time: formatTime(detail.startedAt) }) }}</span>
          </footer>
        </template>
      </section>
    </div>
    <template #footer>
      <UiButton variant="quiet" size="sm" :loading="detailLoading" @click="emit('refresh')">
        <RefreshCw v-if="!detailLoading" class="h-3.5 w-3.5" />
        {{ t("刷新") }}
      </UiButton>
      <UiButton variant="quiet" size="sm" @click="emit('update:open', false)">{{ t("关闭") }}</UiButton>
    </template>
  </UiDialog>
</template>

<style scoped>
.st-task-center {
  display: grid;
  grid-template-columns: 260px minmax(0, 1fr);
  gap: 12px;
  height: clamp(400px, calc(min(94dvh, 860px) - 188px), 720px);
  min-height: 0;
}
.st-task-sidebar {
  display: flex;
  flex-direction: column;
  gap: 6px;
  min-width: 0;
  min-height: 0;
}
.st-task-sidebar-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding: 0 2px;
}
.st-task-sidebar-title {
  color: var(--st-ink-2);
  font-size: 11.5px;
  font-weight: 600;
}
.st-task-sidebar-count {
  color: var(--st-ink-3);
  font-size: 11px;
}
.st-task-list {
  display: flex;
  flex: 1 1 auto;
  flex-direction: column;
  gap: 5px;
  min-height: 0;
  max-height: none;
  overflow-y: auto;
  padding-right: 2px;
}
.st-task-list-empty {
  display: flex;
  flex: 1;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 5px;
  min-height: 0;
  padding: 16px 12px;
  border: 1px dashed var(--st-line);
  border-radius: 10px;
  color: var(--st-ink-3);
  text-align: center;
  font-size: 11.5px;
  line-height: 1.55;
}
.st-task-list-empty p {
  margin: 0;
}
.st-task-item {
  display: flex;
  align-items: flex-start;
  justify-content: flex-start;
  gap: 7px;
  width: 100%;
  height: auto;
  margin: 0;
  padding: 8px 9px;
  font-weight: inherit;
  line-height: inherit;
  white-space: normal;
  border: 1px solid var(--st-line);
  border-radius: 9px;
  background: var(--st-bg);
  color: var(--st-ink);
  text-align: left;
  cursor: pointer;
  transition:
    border-color var(--st-t-fast) var(--st-ease),
    background-color var(--st-t-fast) var(--st-ease),
    box-shadow var(--st-t-fast) var(--st-ease);
}
@media (hover: hover) and (pointer: fine) {
  .st-task-item:hover {
    border-color: var(--st-line-2);
    background: var(--st-bg-soft);
  }
}
.st-task-item:focus-visible {
  outline: 2px solid var(--st-brand);
  outline-offset: 1px;
}
.st-task-item.is-active {
  border-color: var(--st-brand-line);
  background: var(--st-brand-soft);
  box-shadow: 0 0 0 1px var(--st-brand-line);
}
.st-task-item-icon,
.st-task-detail-icon {
  display: inline-flex;
  flex: none;
  align-items: center;
  justify-content: center;
  width: 26px;
  height: 26px;
  border: 1px solid var(--st-line);
  border-radius: 8px;
  background: var(--st-bg-soft);
  color: var(--st-ink-3);
}
.st-task-detail-icon {
  width: 32px;
  height: 32px;
  border-radius: 10px;
}
.st-task-item-icon.is-running,
.st-task-detail-icon.is-running {
  border-color: var(--st-brand-line);
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
}
.st-task-item-icon.is-queued,
.st-task-detail-icon.is-queued {
  border-color: color-mix(in srgb, var(--st-warn) 32%, transparent);
  background: var(--st-warn-soft);
  color: var(--st-warn);
}
.st-task-item-icon.is-success,
.st-task-detail-icon.is-success {
  border-color: color-mix(in srgb, var(--st-ok) 32%, transparent);
  background: var(--st-ok-soft);
  color: var(--st-ok);
}
.st-task-item-icon.is-error,
.st-task-detail-icon.is-error {
  border-color: color-mix(in srgb, var(--st-danger) 32%, transparent);
  background: var(--st-danger-soft);
  color: var(--st-danger);
}
.st-task-item-content {
  display: flex;
  flex: 1;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
}
.st-task-item-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 6px;
}
.st-task-item-action {
  overflow: hidden;
  color: var(--st-ink);
  font-size: 12px;
  font-weight: 600;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.st-task-item-time {
  flex: none;
  color: var(--st-ink-3);
  font-family: var(--st-font-mono);
  font-size: 11px;
}
.st-task-item-name {
  overflow: hidden;
  color: var(--st-ink-2);
  font-size: 11.5px;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.st-task-item-meta {
  overflow: hidden;
  color: var(--st-ink-3);
  font-size: 11px;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.st-task-item-meta .is-running { color: var(--st-brand-text); }
.st-task-item-meta .is-queued { color: var(--st-warn); }
.st-task-item-meta .is-success { color: var(--st-ok); }
.st-task-item-meta .is-error { color: var(--st-danger); }
.st-task-detail {
  display: flex;
  flex-direction: column;
  gap: 8px;
  min-width: 0;
  min-height: 0;
}
.st-task-detail-empty {
  display: flex;
  flex: 1;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 6px;
  min-height: 0;
  border: 1px dashed var(--st-line);
  border-radius: 10px;
  color: var(--st-ink-3);
  font-size: 12px;
}
.st-task-detail-empty p {
  margin: 0;
}
.st-task-detail-head {
  display: flex;
  flex: none;
  flex-direction: column;
  gap: 6px;
  padding: 10px 12px;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg-soft);
}
.st-task-detail-title-row {
  display: flex;
  flex-wrap: wrap;
  align-items: flex-start;
  justify-content: space-between;
  gap: 6px 10px;
}
.st-task-detail-main {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
}
.st-task-detail-title {
  margin: 0;
  color: var(--st-ink);
  font-family: var(--st-font-display);
  font-size: 14px;
  font-weight: 650;
  line-height: 1.35;
}
.st-task-detail-sub {
  margin: 2px 0 0;
  color: var(--st-ink-2);
  font-size: 11.5px;
  line-height: 1.5;
  word-break: break-word;
}
.st-task-stage {
  color: var(--st-ink);
  font-weight: 600;
}
.st-task-detail-meta {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
}
.st-task-elapsed {
  color: var(--st-ink-3);
  font-size: 11px;
  white-space: nowrap;
}
.st-task-progress {
  height: 4px;
  overflow: hidden;
  border-radius: 999px;
  background: var(--st-bg);
  box-shadow: 0 0 0 1px var(--st-line) inset;
}
.st-task-progress-bar {
  display: block;
  width: 34%;
  height: 100%;
  border-radius: inherit;
  background: var(--st-brand);
  animation: st-task-progress 1.3s ease-in-out infinite;
}
@keyframes st-task-progress {
  0% { transform: translateX(-105%); }
  100% { transform: translateX(320%); }
}
.st-task-error {
  margin: 0;
  padding: 7px 9px;
  border-radius: 7px;
  background: var(--st-danger-soft);
  color: var(--st-danger);
  font-size: 11.5px;
  line-height: 1.5;
  word-break: break-word;
}
.st-task-console {
  display: flex;
  flex: 1 1 auto;
  flex-direction: column;
  min-width: 0;
  min-height: 0;
  overflow: hidden;
  border: 1px solid #1e293b;
  border-radius: 10px;
  background: #0b1018;
}
.st-task-console-head {
  display: flex;
  flex: none;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 6px 10px;
  padding: 7px 10px;
  border-bottom: 1px solid rgba(148, 163, 184, 0.16);
  background: #111827;
  color: #cbd5e1;
  font-size: 11.5px;
}
.st-task-console-title {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  font-weight: 600;
}
.st-task-log-count {
  color: #94a3b8;
  font-weight: 400;
  font-size: 11px;
}
.st-task-console-actions {
  display: inline-flex;
  align-items: center;
  gap: 6px;
}
.st-task-console-btn {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  height: 24px;
  margin-left: 0;
  padding: 0 8px;
  border: 1px solid rgba(148, 163, 184, 0.24);
  border-radius: 6px;
  background: rgba(15, 23, 42, 0.65);
  color: #cbd5e1;
  font-size: 11px;
  cursor: pointer;
  transition:
    background-color var(--st-t-fast) var(--st-ease),
    color var(--st-t-fast) var(--st-ease),
    border-color var(--st-t-fast) var(--st-ease);
}
@media (hover: hover) and (pointer: fine) {
  .st-task-console-btn:hover:not(:disabled) {
    border-color: rgba(148, 163, 184, 0.45);
    background: rgba(30, 41, 59, 0.85);
    color: #f1f5f9;
  }
}
.st-task-console-btn.is-copied,
.st-task-console-btn.is-copied svg {
  color: var(--st-ok);
}
.st-task-console-btn.is-on {
  border-color: rgba(96, 165, 250, 0.55);
  background: rgba(37, 99, 235, 0.22);
  color: #bfdbfe;
}
.st-task-console-btn:disabled {
  opacity: 0.45;
  cursor: not-allowed;
}
.st-task-console-btn:focus-visible {
  outline: 2px solid #60a5fa;
  outline-offset: 1px;
}
.st-task-console-body {
  flex: 1 1 0;
  height: auto;
  min-height: 0;
  overflow-y: auto;
  padding: 9px 12px;
  color: #dbe4f0;
  font-family: var(--st-font-mono);
  font-size: 11.5px;
  line-height: 1.6;
  scrollbar-color: #334155 transparent;
}
.st-task-console-body::-webkit-scrollbar {
  width: 8px;
  height: 8px;
}
.st-task-console-body::-webkit-scrollbar-thumb {
  border-radius: 999px;
  background: #334155;
}
.st-task-console-empty {
  margin: 0;
  color: #64748b;
}
.st-task-log-line {
  display: flex;
  gap: 10px;
  padding: 1px 0;
}
.st-task-log-time {
  flex: none;
  color: #64748b;
  user-select: none;
}
.st-task-log-text {
  min-width: 0;
  white-space: pre-wrap;
  word-break: break-word;
}
.st-task-log-success .st-task-log-text { color: #4ade80; }
.st-task-log-warn .st-task-log-text { color: #fbbf24; }
.st-task-log-error .st-task-log-text { color: #fb7185; }
.st-task-detail-foot {
  display: flex;
  flex: none;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px 12px;
  color: var(--st-ink-3);
  font-size: 11px;
}
@media (max-width: 767px) {
  .st-task-center {
    grid-template-columns: minmax(0, 1fr);
    gap: 10px;
    height: auto;
    min-height: 0;
  }
  .st-task-list {
    flex: none;
    max-height: clamp(220px, 32dvh, 320px);
  }
  .st-task-list-empty {
    min-height: 160px;
  }
  .st-task-console {
    flex: none;
  }
  .st-task-console-body {
    flex: none;
    height: clamp(320px, 46dvh, 460px);
    min-height: 280px;
  }
  .st-task-detail-empty {
    min-height: 240px;
  }
}
</style>
