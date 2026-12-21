<script setup lang="ts">
import { RefreshCw } from "lucide-vue-next";

withDefaults(defineProps<{ label?: string }>(), { label: "正在加载..." });
</script>

<template>
  <div
    class="st-card flex items-center justify-center gap-2.5 px-5 py-16 text-xs text-ink-3"
    role="status"
    aria-live="polite"
  >
    <el-icon class="is-loading"><RefreshCw class="h-3.5 w-3.5" /></el-icon>
    <span>{{ label }}</span>
  </div>
</template>
