<script setup lang="ts">
withDefaults(
  defineProps<{
    size?: "sm" | "md" | "lg" | "xl";
  }>(),
  { size: "md" },
);
</script>

<template>
  <span class="st-brand-mark" :class="`st-brand-mark--${size}`" aria-hidden="true">
    <svg viewBox="0 0 32 32" fill="none">
      <path
        d="M16 3.5 27 7.4v8.3c0 6.5-4.4 11.5-11 13.8C9.4 27.2 5 22.2 5 15.7V7.4L16 3.5Z"
        stroke="currentColor"
        stroke-width="2.1"
        stroke-linejoin="round"
      />
      <path
        d="M10.5 16.2h4l1.9-4.3 3 8.6 1.5-4.3h2.6"
        stroke="currentColor"
        stroke-width="2.1"
        stroke-linecap="round"
        stroke-linejoin="round"
      />
    </svg>
  </span>
</template>
