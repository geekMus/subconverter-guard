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
    size?: "sm" | "md" | "lg";
    variant?: "modal" | "drawer";
  }>(),
  { size: "md", variant: "modal" },
);

const emit = defineEmits<{
  (e: "update:open", open: boolean): void;
}>();

const contentClass = computed(() => {
  if (props.variant === "drawer") return "st-dialog st-drawer max-w-xl";
  const widths = {
    sm: "max-w-[430px]",
    md: "max-w-[540px]",
    lg: "max-w-[680px]",
  };
  return `st-dialog ${widths[props.size]}`;
});
</script>

<template>
  <DialogRoot :open="open" @update:open="emit('update:open', $event)">
    <DialogPortal>
      <DialogOverlay class="st-dialog-overlay" />
      <DialogContent :class="contentClass">
        <div
          class="flex shrink-0 items-start justify-between gap-4 border-b border-line px-5 py-4 sm:px-6 sm:py-5"
        >
          <div class="flex min-w-0 items-start gap-3">
            <slot name="icon" />
            <div class="min-w-0">
              <DialogTitle
                class="font-display text-[1.05rem] font-semibold tracking-[-0.02em] text-ink"
              >
                {{ title }}
              </DialogTitle>
              <DialogDescription
                v-if="description"
                class="mt-1 text-[0.8rem] leading-relaxed text-ink-3"
              >
                {{ description }}
              </DialogDescription>
            </div>
          </div>
          <DialogClose class="st-icon-btn -mt-1 -mr-1.5" aria-label="关闭">
            <X class="h-4 w-4" />
          </DialogClose>
        </div>
        <slot />
      </DialogContent>
    </DialogPortal>
  </DialogRoot>
</template>
