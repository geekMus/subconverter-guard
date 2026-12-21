<script setup lang="ts">
import { computed } from "vue";

type ButtonVariant = "primary" | "quiet" | "ghost" | "soft" | "danger" | "danger-quiet";
type ButtonSize = "sm" | "md" | "lg";

const props = withDefaults(
  defineProps<{
    variant?: ButtonVariant;
    size?: ButtonSize;
    type?: "button" | "submit" | "reset";
    loading?: boolean;
    disabled?: boolean;
    block?: boolean;
    iconOnly?: boolean;
  }>(),
  {
    variant: "quiet",
    size: "md",
    type: "button",
    loading: false,
    disabled: false,
    block: false,
    iconOnly: false,
  },
);

const classes = computed(() => [
  "st-btn",
  `st-btn--${props.variant}`,
  props.size !== "md" ? `st-btn--${props.size}` : "",
  props.block ? "st-btn--block" : "",
  props.iconOnly ? "st-btn--icon" : "",
  props.loading ? "is-loading" : "",
]);
</script>

<template>
  <el-button
    :class="classes"
    :native-type="type"
    :loading="loading"
    :disabled="disabled"
    :aria-busy="loading ? 'true' : undefined"
  >
    <slot />
  </el-button>
</template>
