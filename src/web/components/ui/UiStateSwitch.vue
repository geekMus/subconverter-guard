<script setup lang="ts">
import { Check, X } from "lucide-vue-next";

withDefaults(
  defineProps<{
    modelValue: boolean;
    disabled?: boolean;
    label?: string;
    onText?: string;
    offText?: string;
  }>(),
  { disabled: false, onText: "", offText: "" },
);

const emit = defineEmits<{
  (e: "update:modelValue", value: boolean): void;
}>();
</script>

<template>
  <button
    type="button"
    role="switch"
    class="st-state-switch"
    :class="{ 'is-on': modelValue }"
    :aria-checked="modelValue"
    :aria-label="label"
    :disabled="disabled"
    @click="emit('update:modelValue', !modelValue)"
  >
    <span class="st-state-switch__thumb" aria-hidden="true">
      <Check v-if="modelValue" class="h-3 w-3" />
      <X v-else class="h-3 w-3" />
    </span>
    <span class="st-state-switch__text" aria-hidden="true">
      {{ modelValue ? onText : offText }}
    </span>
  </button>
</template>

<style scoped>
.st-state-switch {
  position: relative;
  display: inline-flex;
  flex: none;
  align-items: center;
  justify-content: flex-end;
  width: 96px;
  height: 34px;
  padding: 0 10px 0 38px;
  border: 1px solid var(--st-line-2);
  border-radius: 999px;
  background: var(--st-bg-soft);
  color: var(--st-ink-3);
  font-size: 11.5px;
  font-weight: 600;
  line-height: 1;
  cursor: pointer;
  transition:
    background var(--st-t-fast) var(--st-ease),
    border-color var(--st-t-fast) var(--st-ease),
    color var(--st-t-fast) var(--st-ease),
    box-shadow var(--st-t-fast) var(--st-ease);
}
.st-state-switch.is-on {
  justify-content: flex-start;
  padding: 0 38px 0 10px;
  border-color: var(--st-brand-line);
  background: color-mix(in srgb, var(--st-brand) 13%, var(--st-bg));
  color: var(--st-brand-text);
}
@media (hover: hover) and (pointer: fine) {
  .st-state-switch:not(:disabled):hover {
    border-color: var(--st-ink-3);
  }
  .st-state-switch.is-on:not(:disabled):hover {
    border-color: var(--st-brand);
  }
}
.st-state-switch:focus-visible {
  outline: none;
  box-shadow: 0 0 0 3px var(--st-brand-soft);
}
.st-state-switch:disabled {
  opacity: 0.55;
  cursor: not-allowed;
}
.st-state-switch__thumb {
  position: absolute;
  top: 3px;
  left: 3px;
  display: grid;
  place-items: center;
  width: 26px;
  height: 26px;
  border-radius: 999px;
  background: #fff;
  color: var(--st-ink-3);
  box-shadow: 0 1px 3px rgba(15, 23, 42, 0.18);
  transition:
    transform 0.24s var(--st-ease),
    color var(--st-t-fast) var(--st-ease);
}
.st-state-switch.is-on .st-state-switch__thumb {
  transform: translateX(62px);
  color: var(--st-brand);
}
.st-state-switch__text {
  display: block;
  overflow: hidden;
  white-space: nowrap;
}
</style>
