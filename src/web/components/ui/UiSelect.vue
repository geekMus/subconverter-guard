<script setup lang="ts">
import { Check, ChevronDown } from "lucide-vue-next";
import {
  SelectContent,
  SelectIcon,
  SelectItem,
  SelectItemIndicator,
  SelectItemText,
  SelectPortal,
  SelectRoot,
  SelectTrigger,
  SelectValue,
  SelectViewport,
} from "reka-ui";
import { computed } from "vue";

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
const internalValue = computed(() => {
  if (props.modelValue === "") {
    return hasEmptyOption.value ? EMPTY_VALUE : undefined;
  }
  return props.modelValue;
});

function optionValue(value: string): string {
  return value === "" ? EMPTY_VALUE : value;
}

function handleValueChange(value: string | undefined) {
  if (value === undefined) return;
  emit("update:modelValue", value === EMPTY_VALUE ? "" : value);
}
</script>

<template>
  <SelectRoot
    :model-value="internalValue"
    :disabled="disabled"
    @update:model-value="handleValueChange"
  >
    <SelectTrigger class="st-select-trigger" :aria-label="ariaLabel || undefined">
      <SelectValue class="st-select-value" :placeholder="placeholder" />
      <SelectIcon class="st-select-icon">
        <ChevronDown class="h-3.5 w-3.5" />
      </SelectIcon>
    </SelectTrigger>
    <SelectPortal>
      <SelectContent
        class="st-select-content"
        position="popper"
        :side-offset="6"
        :collision-padding="8"
      >
        <SelectViewport class="st-select-viewport">
          <SelectItem
            v-for="opt in options"
            :key="opt.value"
            :value="optionValue(opt.value)"
            :disabled="opt.disabled"
            class="st-select-item"
          >
            <SelectItemText>{{ opt.label }}</SelectItemText>
            <SelectItemIndicator class="st-select-indicator">
              <Check class="h-3.5 w-3.5" />
            </SelectItemIndicator>
          </SelectItem>
        </SelectViewport>
      </SelectContent>
    </SelectPortal>
  </SelectRoot>
</template>
