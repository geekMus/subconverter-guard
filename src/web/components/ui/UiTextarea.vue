<script setup lang="ts">
withDefaults(
  defineProps<{
    modelValue: string;
    rows?: number;
    placeholder?: string;
    disabled?: boolean;
    mono?: boolean;
    ariaLabel?: string;
  }>(),
  { rows: 3, placeholder: "", disabled: false, mono: true, ariaLabel: "" },
);

const emit = defineEmits<{
  (e: "update:modelValue", value: string): void;
}>();
</script>

<template>
  <el-input
    class="st-textarea"
    :class="{ mono }"
    type="textarea"
    :model-value="modelValue"
    :rows="rows"
    :placeholder="placeholder"
    :disabled="disabled"
    :aria-label="ariaLabel || undefined"
    resize="none"
    @update:model-value="emit('update:modelValue', String($event ?? ''))"
  />
</template>
