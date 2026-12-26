<script setup lang="ts">
defineProps<{ open: boolean }>();
</script>

<template>
  <div class="st-collapse" :class="{ 'is-open': open }" :aria-hidden="!open" :inert="!open">
    <div class="st-collapse__inner">
      <div class="st-collapse__content">
        <slot />
      </div>
    </div>
  </div>
</template>

<style scoped>
.st-collapse {
  display: grid;
  grid-template-rows: 0fr;
  min-width: 0;
  opacity: 0;
  visibility: hidden;
  transition:
    grid-template-rows 0.34s cubic-bezier(0.22, 1, 0.36, 1),
    opacity 0.2s cubic-bezier(0.2, 0.8, 0.2, 1),
    visibility 0s linear 0.34s;
}

.st-collapse.is-open {
  grid-template-rows: 1fr;
  opacity: 1;
  visibility: visible;
  transition:
    grid-template-rows 0.34s cubic-bezier(0.22, 1, 0.36, 1),
    opacity 0.24s cubic-bezier(0.2, 0.8, 0.2, 1) 0.03s,
    visibility 0s linear 0s;
}

.st-collapse__inner {
  min-height: 0;
  overflow: hidden;
}

.st-collapse__content {
  min-width: 0;
  transform: translateY(-4px);
  transition: transform 0.34s cubic-bezier(0.22, 1, 0.36, 1);
}

.st-collapse.is-open > .st-collapse__inner > .st-collapse__content {
  transform: translateY(0);
}

@media (prefers-reduced-motion: reduce) {
  .st-collapse,
  .st-collapse.is-open,
  .st-collapse__content {
    transition: none;
  }
}
</style>
