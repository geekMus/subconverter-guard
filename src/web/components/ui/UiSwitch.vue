<script setup lang="ts">
withDefaults(
  defineProps<{
    modelValue: boolean;
    disabled?: boolean;
    label?: string;
  }>(),
  { disabled: false },
);

const emit = defineEmits<{
  (e: "update:modelValue", value: boolean): void;
}>();
</script>

<template>
  <el-switch
    class="st-el-switch"
    :model-value="modelValue"
    :disabled="disabled"
    :aria-label="label"
    @update:model-value="(value: string | number | boolean) => emit('update:modelValue', value === true)"
  />
</template>
