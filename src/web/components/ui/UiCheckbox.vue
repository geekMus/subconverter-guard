<script setup lang="ts">
withDefaults(
  defineProps<{
    modelValue: boolean;
    label?: string;
    disabled?: boolean;
  }>(),
  { label: "", disabled: false },
);

const emit = defineEmits<{
  (e: "update:modelValue", value: boolean): void;
}>();
</script>

<template>
  <el-checkbox
    class="st-el-checkbox"
    :model-value="modelValue"
    :disabled="disabled"
    @update:model-value="(value: string | number | boolean) => emit('update:modelValue', value === true)"
  >
    {{ label }}
  </el-checkbox>
</template>
