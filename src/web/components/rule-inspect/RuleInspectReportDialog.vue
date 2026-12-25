<script setup lang="ts">
import { t } from "@shared/i18n";
import type { RuleInspection } from "@shared/types";
import { ClipboardCheck, Pencil, X } from "lucide-vue-next";
import { nextTick, ref, useId } from "vue";
import RuleInspectReport from "./RuleInspectReport.vue";

const props = withDefaults(
  defineProps<{
    open: boolean;
    report: RuleInspection | null;
    variant?: "admin" | "public";
    showFork?: boolean;
  }>(),
  { variant: "admin", showFork: true },
);

const emit = defineEmits<{
  (e: "update:open", open: boolean): void;
  (e: "fork"): void;
}>();

const titleId = useId();
const titleRef = ref<HTMLHeadingElement | null>(null);

function close() {
  emit("update:open", false);
}

function handleOpened() {
  void nextTick(() => {
    const active = document.activeElement;
    if (
      active instanceof HTMLElement &&
      (active.matches("input, textarea, select, [contenteditable='true']") ||
        active.closest(".el-select"))
    ) {
      active.blur();
    }
    // 焦点交由弹窗标题承载，避免移动端弹窗自动聚焦输入框并弹出输入法。
    titleRef.value?.focus({ preventScroll: true });
  });
}
</script>

<template>
  <el-dialog
    :model-value="props.open"
    width="min(1120px, calc(100vw - 32px))"
    :show-close="false"
    align-center
    append-to-body
    destroy-on-close
    :close-on-click-modal="true"
    :close-on-press-escape="true"
    class="ri-report-dialog"
    :class="'ri-report-dialog--' + props.variant"
    modal-class="ri-report-dialog-overlay"
    role="dialog"
    aria-modal="true"
    :aria-labelledby="titleId"
    @update:model-value="emit('update:open', $event)"
    @opened="handleOpened"
  >
    <template #header>
      <header class="ri-report-bar">
        <span class="ri-report-bar-icon" aria-hidden="true"><ClipboardCheck /></span>
        <div class="ri-report-bar-copy">
          <h2 :id="titleId" ref="titleRef" tabindex="-1" class="ri-report-bar-title">
            {{ t("规则检验报告") }}
          </h2>
        </div>
        <button
          type="button"
          class="ri-report-bar-close"
          :aria-label="t('关闭')"
          :title="t('关闭')"
          @click="close"
        >
          <X aria-hidden="true" />
        </button>
      </header>
    </template>

    <div class="ri-report-scroll">
      <RuleInspectReport v-if="props.report" :report="props.report" />
    </div>

    <template #footer>
      <footer class="ri-report-foot">
        <span class="ri-report-foot-note">{{ t("报告基于当前规则内容实时分析生成") }}</span>
        <div class="flex flex-wrap items-center gap-2">
          <button
            v-if="props.variant === 'admin' && props.showFork && props.report"
            type="button"
            class="ri-btn ri-btn--primary"
            @click="emit('fork')"
          >
            <Pencil aria-hidden="true" />
            {{ props.report.targetKind === "internal" ? t("前往编辑") : t("派生为规则") }}
          </button>
          <button type="button" class="ri-btn ri-btn--soft" @click="close">
            {{ t("关闭") }}
          </button>
        </div>
      </footer>
    </template>
  </el-dialog>
</template>
