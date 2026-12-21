<script setup lang="ts">
import { computed } from "vue";

export interface SegmentedOption {
  value: string;
  label: string;
  count?: number;
  disabled?: boolean;
}

const props = defineProps<{
  modelValue: string;
  options: SegmentedOption[];
  ariaLabel?: string;
}>();

const emit = defineEmits<{
  (e: "update:modelValue", value: string): void;
}>();

const segmentedOptions = computed(() =>
  props.options.map((opt) => ({
    value: opt.value,
    label: opt.label,
    disabled: opt.disabled ?? false,
    count: opt.count,
  })),
);
</script>

<template>
  <el-segmented
    class="st-el-segmented"
    :model-value="modelValue"
    :options="segmentedOptions"
    :aria-label="ariaLabel"
    @update:model-value="(value: string | number | boolean) => emit('update:modelValue', String(value))"
  >
    <template #default="{ item }">
      {{ item.label }}
      <span v-if="item.count !== undefined" class="st-seg-count">{{ item.count }}</span>
    </template>
  </el-segmented>
</template>
