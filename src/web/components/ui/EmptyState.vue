<script setup lang="ts">
import type { Component } from "vue";

defineProps<{
  icon?: Component;
  title: string;
  description?: string;
}>();
</script>

<template>
  <div class="flex flex-col items-center justify-center px-6 py-14 text-center">
    <div
      v-if="icon"
      class="mb-4 flex h-14 w-14 items-center justify-center rounded-2xl border border-line bg-soft text-ink-3"
    >
      <component :is="icon" class="h-6 w-6" />
    </div>
    <p class="font-display text-[0.95rem] font-semibold text-ink">{{ title }}</p>
    <p v-if="description" class="mt-1 max-w-[36ch] text-xs leading-relaxed text-ink-3">
      {{ description }}
    </p>
    <div v-if="$slots.action" class="mt-5">
      <slot name="action" />
    </div>
  </div>
</template>
