<script setup lang="ts">
import { Loader2 } from "lucide-vue-next";
import { Primitive } from "reka-ui";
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
  <Primitive
    as="button"
    :type="type"
    :disabled="disabled || loading"
    :aria-busy="loading ? 'true' : undefined"
    :class="classes"
  >
    <Loader2 v-if="loading" class="st-btn__spinner" aria-hidden="true" />
    <slot />
  </Primitive>
</template>
