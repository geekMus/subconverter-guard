<script setup lang="ts">
import UiButton from "./UiButton.vue";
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
    <p class="st-dialog-message">{{ message }}</p>
    <template #footer>
      <UiButton
        variant="quiet"
        size="sm"
        :disabled="loading"
        @click="emit('update:open', false)"
      >
        {{ cancelLabel }}
      </UiButton>
      <UiButton
        :variant="tone === 'danger' ? 'danger' : 'primary'"
        size="sm"
        :loading="loading"
        @click="emit('confirm')"
      >
        {{ loading ? "处理中..." : confirmLabel }}
      </UiButton>
    </template>
  </UiDialog>
</template>
