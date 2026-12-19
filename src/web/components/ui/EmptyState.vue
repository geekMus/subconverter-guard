<script setup lang="ts">
import type { Component } from "vue";

defineProps<{
  icon?: Component;
  title: string;
  description?: string;
}>();
</script>

<template>
  <div class="st-empty">
    <component :is="icon" v-if="icon" class="st-empty-icon" />
    <p class="st-empty-title">{{ title }}</p>
    <p v-if="description" class="st-empty-desc">{{ description }}</p>
    <div v-if="$slots.action" class="st-empty-action">
      <slot name="action" />
    </div>
  </div>
</template>
