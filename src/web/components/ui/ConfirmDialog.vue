<script setup lang="ts">
import UiDialog from "./UiDialog.vue";

withDefaults(
  defineProps<{
    open: boolean;
    title: string;
    message: string;
    confirmLabel?: string;
    cancelLabel?: string;
    loading?: boolean;
    tone?: "danger" | "primary";
  }>(),
  { confirmLabel: "确认", cancelLabel: "取消", loading: false, tone: "danger" },
);

const emit = defineEmits<{
  (e: "update:open", open: boolean): void;
  (e: "confirm"): void;
}>();
</script>

<template>
  <UiDialog :open="open" :title="title" size="sm" @update:open="emit('update:open', $event)">
    <div class="px-6 py-5">
      <p class="text-[0.85rem] leading-relaxed text-ink-2">{{ message }}</p>
    </div>
    <div class="flex items-center justify-end gap-2 border-t border-line bg-soft px-6 py-4">
      <button
        type="button"
        class="st-btn st-btn--quiet st-btn--sm"
        :disabled="loading"
        @click="emit('update:open', false)"
      >
        {{ cancelLabel }}
      </button>
      <button
        type="button"
        class="st-btn st-btn--sm"
        :class="tone === 'danger' ? 'st-btn--danger' : 'st-btn--primary'"
        :disabled="loading"
        @click="emit('confirm')"
      >
        {{ loading ? "处理中..." : confirmLabel }}
      </button>
    </div>
  </UiDialog>
</template>
