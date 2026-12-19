<script setup lang="ts">
import { X } from "lucide-vue-next";
import {
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogOverlay,
  DialogPortal,
  DialogRoot,
  DialogTitle,
} from "reka-ui";
import { computed } from "vue";

const props = withDefaults(
  defineProps<{
    open: boolean;
    title: string;
    description?: string;
    size?: "sm" | "md" | "lg" | "xl";
  }>(),
  { size: "md" },
);

const emit = defineEmits<{
  (e: "update:open", open: boolean): void;
}>();

const widthClass = computed(() => {
  const widths = {
    sm: "max-w-[420px]",
    md: "max-w-[560px]",
    lg: "max-w-[720px]",
    xl: "max-w-[860px]",
  };
  return widths[props.size];
});
</script>

<template>
  <DialogRoot :open="open" @update:open="emit('update:open', $event)">
    <DialogPortal>
      <DialogOverlay class="st-dialog-overlay" />
      <DialogContent class="st-dialog" :class="widthClass">
        <header class="st-dialog-head">
          <div class="st-dialog-heading">
            <slot name="icon" />
            <div class="st-dialog-heading-copy">
              <DialogTitle class="st-dialog-title">{{ title }}</DialogTitle>
              <DialogDescription v-if="description" class="st-dialog-description">
                {{ description }}
              </DialogDescription>
            </div>
          </div>
          <DialogClose class="st-icon-btn st-dialog-close" aria-label="关闭">
            <X class="h-4 w-4" />
          </DialogClose>
        </header>
        <div class="st-dialog-body">
          <slot />
        </div>
        <footer v-if="$slots.footer" class="st-dialog-foot">
          <slot name="footer" />
        </footer>
      </DialogContent>
    </DialogPortal>
  </DialogRoot>
</template>
