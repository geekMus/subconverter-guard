<script setup lang="ts">
import { ref } from "vue";

withDefaults(
  defineProps<{
    as?: string;
    axis?: "x" | "y" | "both";
  }>(),
  { as: "div", axis: "y" },
);

const element = ref<HTMLElement | null>(null);

function scrollToTop() {
  element.value?.scrollTo({ top: 0 });
}

defineExpose({ element, scrollToTop });
</script>

<template>
  <component :is="as" ref="element" class="st-scroll-area" :data-scroll-axis="axis">
    <slot />
  </component>
</template>
