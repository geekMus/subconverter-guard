<script setup lang="ts">
import { Check } from "lucide-vue-next";
import { CheckboxIndicator, CheckboxRoot } from "reka-ui";
import { useId } from "vue";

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

const id = useId();
</script>

<template>
  <label class="st-checkbox" :class="{ 'st-checkbox--disabled': disabled }" :for="id">
    <CheckboxRoot
      :id="id"
      :model-value="modelValue"
      :disabled="disabled"
      :aria-label="label"
      class="st-checkbox-box"
      @update:model-value="emit('update:modelValue', $event === true)"
    >
      <CheckboxIndicator class="st-checkbox-indicator">
        <Check class="h-3 w-3" stroke-width="3" />
      </CheckboxIndicator>
    </CheckboxRoot>
    <span v-if="label" class="st-checkbox-label">{{ label }}</span>
  </label>
</template>
