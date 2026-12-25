<script setup lang="ts">
import { computed } from "vue";
import { POPUP_OFFSET } from "../../popupOffset";

export interface SelectOption {
  value: string;
  label: string;
  disabled?: boolean;
}

const props = withDefaults(
  defineProps<{
    modelValue: string;
    options: SelectOption[];
    placeholder?: string;
    disabled?: boolean;
    ariaLabel?: string;
  }>(),
  { placeholder: "", disabled: false, ariaLabel: "" },
);

const emit = defineEmits<{
  (e: "update:modelValue", value: string): void;
}>();

const EMPTY_VALUE = "__st_empty__";
const hasEmptyOption = computed(() => props.options.some((opt) => opt.value === ""));
const internalValue = computed(() =>
  props.modelValue === "" && hasEmptyOption.value ? EMPTY_VALUE : props.modelValue,
);
function optionValue(value: string): string {
  return value === "" ? EMPTY_VALUE : value;
}
function handleUpdate(value: string | number | boolean | undefined) {
  if (value == null) return;
  const text = String(value);
  emit("update:modelValue", text === EMPTY_VALUE ? "" : text);
}
</script>

<template>
  <el-select
    class="st-el-select"
    :model-value="internalValue"
    :placeholder="placeholder"
    :disabled="disabled"
    :show-arrow="false"
    :offset="POPUP_OFFSET"
    :aria-label="ariaLabel || undefined"
    @update:model-value="handleUpdate"
  >
    <el-option
      v-for="opt in options"
      :key="opt.value"
      :label="opt.label"
      :value="optionValue(opt.value)"
      :disabled="opt.disabled"
    />
  </el-select>
</template>
