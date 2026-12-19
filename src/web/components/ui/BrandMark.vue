<script setup lang="ts">
import brandMarkSrc from "../../assets/brand-mark.png";

withDefaults(
  defineProps<{
    size?: "sm" | "md" | "lg" | "xl";
  }>(),
  { size: "md" },
);
</script>

<template>
  <span class="st-brand-mark" :class="`st-brand-mark--${size}`" aria-hidden="true">
    <img :src="brandMarkSrc" alt="" draggable="false" />
  </span>
</template>
