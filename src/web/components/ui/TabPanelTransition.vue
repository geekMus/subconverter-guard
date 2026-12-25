<script setup lang="ts">
withDefaults(
  defineProps<{
    mode?: "out-in" | "in-out" | "default";
  }>(),
  { mode: "out-in" },
);
</script>

<template>
  <Transition name="sg-tab-panel" :mode="mode === 'default' ? undefined : mode">
    <slot />
  </Transition>
</template>

<!-- 全局类：公开页与后台两套独立构建共用同一套 Tab 面板过渡。 -->
<style>
.sg-tab-panel-enter-active {
  transition:
    opacity 170ms cubic-bezier(0.2, 0.8, 0.2, 1),
    transform 170ms cubic-bezier(0.2, 0.8, 0.2, 1);
  will-change: opacity, transform;
}

.sg-tab-panel-leave-active {
  transition:
    opacity 110ms cubic-bezier(0.4, 0, 1, 1),
    transform 110ms cubic-bezier(0.4, 0, 1, 1);
  pointer-events: none;
  will-change: opacity, transform;
}

.sg-tab-panel-enter-from {
  opacity: 0;
  transform: translateY(6px);
}

.sg-tab-panel-leave-to {
  opacity: 0;
  transform: translateY(-4px);
}

@media (prefers-reduced-motion: reduce) {
  .sg-tab-panel-enter-active,
  .sg-tab-panel-leave-active {
    transition-duration: 0.01ms !important;
    transform: none !important;
  }
}
</style>
