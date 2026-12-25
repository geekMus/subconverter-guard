<script setup lang="ts">
import { t } from "@shared/i18n";
import { Check, Columns3 } from "lucide-vue-next";
import { computed, ref } from "vue";
import { POPUP_OFFSET } from "../../popupOffset";
import UiButton from "./UiButton.vue";

const props = defineProps<{
  columns: ReadonlyArray<{ key: string; label: string; fixed?: "left" | "right" }>;
  hidden: string[];
  isDefault: boolean;
}>();

const emit = defineEmits<{
  toggle: [key: string];
  reset: [];
}>();

const open = ref(false);
const hiddenSet = computed(() => new Set(props.hidden));
const visibleCount = computed(() => props.columns.filter((column) => !hiddenSet.value.has(column.key)).length);

function isHidden(key: string): boolean {
  return hiddenSet.value.has(key);
}

function isLocked(key: string): boolean {
  return !isHidden(key) && visibleCount.value <= 1;
}

function fixedLabel(fixed: "left" | "right"): string {
  return fixed === "left" ? t("固定左侧") : t("固定右侧");
}
</script>

<template>
  <el-popover
    v-model:visible="open"
    trigger="click"
    placement="bottom-end"
    :width="268"
    :show-arrow="false"
    :offset="POPUP_OFFSET"
    popper-class="st-colset-popper"
    transition="el-zoom-in-top"
  >
    <template #reference>
      <UiButton
        class="st-colset-trigger"
        variant="quiet"
        size="sm"
        :title="t('筛选字段')"
        :aria-label="t('筛选字段')"
        :aria-expanded="open"
      >
        <Columns3 class="h-3.5 w-3.5" aria-hidden="true" />
        {{ t("筛选字段") }}
      </UiButton>
    </template>

    <div class="st-colset-panel">
      <div class="st-colset-head">
        <div class="st-colset-head-text">
          <span class="st-colset-title">{{ t("筛选字段") }}</span>
          <span class="st-colset-count">{{ visibleCount }}/{{ columns.length }}</span>
        </div>
        <button type="button" class="st-colset-reset" :disabled="isDefault" @click="emit('reset')">
          {{ t("恢复默认") }}
        </button>
      </div>
      <div class="st-colset-list" role="group" :aria-label="t('筛选字段')">
        <button
          v-for="column in columns"
          :key="column.key"
          type="button"
          class="st-colset-item"
          :class="{ 'is-visible': !isHidden(column.key) }"
          :aria-pressed="!isHidden(column.key)"
          :disabled="isLocked(column.key)"
          :title="isLocked(column.key) ? t('至少保留一列') : undefined"
          @click="emit('toggle', column.key)"
        >
          <span class="st-colset-check" aria-hidden="true">
            <Check v-if="!isHidden(column.key)" class="h-3 w-3" :stroke-width="2.4" />
          </span>
          <span class="st-colset-name">{{ column.label }}</span>
          <span v-if="column.fixed" class="st-colset-badge">{{ fixedLabel(column.fixed) }}</span>
        </button>
      </div>
    </div>
  </el-popover>
</template>

<style scoped>
.st-colset-trigger {
  flex: none;
}
.st-colset-panel {
  display: flex;
  flex-direction: column;
  gap: 10px;
}
.st-colset-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}
.st-colset-head-text {
  display: flex;
  align-items: baseline;
  gap: 6px;
  min-width: 0;
}
.st-colset-title {
  color: var(--st-ink);
  font-size: 12.5px;
  font-weight: 600;
}
.st-colset-count {
  color: var(--st-ink-3);
  font-family: var(--st-font-mono);
  font-size: 11px;
}
.st-colset-reset {
  flex: none;
  padding: 0;
  border: 0;
  background: transparent;
  color: var(--st-brand);
  font: inherit;
  font-size: 11.5px;
  cursor: pointer;
}
.st-colset-reset:hover:not(:disabled) {
  text-decoration: underline;
}
.st-colset-reset:disabled {
  color: var(--st-ink-3);
  opacity: 0.55;
  cursor: default;
}
.st-colset-list {
  display: flex;
  flex-direction: column;
  gap: 2px;
  max-height: min(58vh, 360px);
  margin: 0 -4px;
  padding: 0 4px;
  overflow-y: auto;
}
.st-colset-item {
  display: flex;
  align-items: center;
  gap: 8px;
  width: 100%;
  padding: 6px 6px;
  border: 0;
  border-radius: 6px;
  background: transparent;
  color: var(--st-ink-2);
  font: inherit;
  font-size: 12px;
  line-height: 1.35;
  text-align: left;
  cursor: pointer;
  transition:
    background-color var(--st-t-fast) var(--st-ease),
    color var(--st-t-fast) var(--st-ease);
}
.st-colset-item:hover:not(:disabled) {
  background: var(--st-bg-soft);
  color: var(--st-ink);
}
.st-colset-item.is-visible {
  color: var(--st-ink);
}
.st-colset-item:disabled {
  opacity: 0.6;
  cursor: not-allowed;
}
.st-colset-check {
  display: inline-flex;
  flex: none;
  align-items: center;
  justify-content: center;
  width: 16px;
  height: 16px;
  border: 1px solid var(--st-line-2);
  border-radius: 4px;
  background: var(--st-bg);
  color: var(--st-brand-ink);
  transition:
    border-color var(--st-t-fast) var(--st-ease),
    background-color var(--st-t-fast) var(--st-ease);
}
.st-colset-item.is-visible .st-colset-check {
  border-color: var(--st-brand);
  background: var(--st-brand);
}
.st-colset-name {
  flex: 1 1 auto;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.st-colset-badge {
  flex: none;
  padding: 1px 5px;
  border: 1px solid var(--st-brand-line);
  border-radius: 4px;
  color: var(--st-brand);
  font-size: 10px;
  line-height: 1.4;
}
@media (max-width: 639px) {
  .st-colset-trigger {
    display: none !important;
  }
}
</style>
