<script setup lang="ts">
import { Inbox } from "lucide-vue-next";
import type { Component } from "vue";

defineProps<{
  icon?: Component;
  title: string;
  description?: string;
}>();
</script>

<template>
  <el-empty class="st-empty" :description="title">
    <template #image>
      <el-icon class="st-empty-icon">
        <component :is="icon ?? Inbox" />
      </el-icon>
    </template>
    <template #description>
      <p class="st-empty-title">{{ title }}</p>
      <p v-if="description" class="st-empty-desc">{{ description }}</p>
    </template>
    <div v-if="$slots.action" class="st-empty-action">
      <slot name="action" />
    </div>
  </el-empty>
</template>
