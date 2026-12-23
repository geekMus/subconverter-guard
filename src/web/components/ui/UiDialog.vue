<script setup lang="ts">
import { X } from "lucide-vue-next";
import { computed, useId } from "vue";
import UiScrollArea from "./UiScrollArea.vue";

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

const titleId = useId();
const width = computed(() => {
  const widths = { sm: 440, md: 600, lg: 760, xl: 920 };
  return `${widths[props.size]}px`;
});
</script>

<template>
  <el-dialog
    :model-value="open"
    :width="width"
    :show-close="false"
    align-center
    append-to-body
    destroy-on-close
    role="dialog"
    aria-modal="true"
    :aria-labelledby="titleId"
    class="st-el-dialog"
    modal-class="st-el-overlay"
    @update:model-value="emit('update:open', $event)"
  >
    <template #header>
      <header class="st-dialog-head">
        <div class="st-dialog-heading">
          <slot name="icon" />
          <div class="st-dialog-heading-copy">
            <h2 :id="titleId" class="st-dialog-title">{{ title }}</h2>
            <p v-if="description" class="st-dialog-description">{{ description }}</p>
          </div>
        </div>
        <el-button
          class="st-el-icon-btn st-dialog-close"
          aria-label="关闭"
          @click="emit('update:open', false)"
        >
          <X class="h-4 w-4" />
        </el-button>
      </header>
    </template>
    <UiScrollArea class="st-dialog-body" axis="y">
      <slot />
    </UiScrollArea>
    <template v-if="$slots.footer" #footer>
      <footer class="st-dialog-foot">
        <slot name="footer" />
      </footer>
    </template>
  </el-dialog>
</template>
