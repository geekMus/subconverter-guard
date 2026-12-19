<script setup lang="ts">
import { nextTick, onBeforeUnmount, onMounted, reactive, ref, watch } from "vue";

export interface SegmentedOption {
  value: string;
  label: string;
  count?: number;
}

const props = defineProps<{
  modelValue: string;
  options: SegmentedOption[];
  ariaLabel?: string;
}>();

const emit = defineEmits<{
  (e: "update:modelValue", value: string): void;
}>();

const containerRef = ref<HTMLElement | null>(null);
const indicator = reactive({ x: 0, y: 0, w: 0, h: 0, ready: false });
let resizeObserver: ResizeObserver | null = null;

function updateIndicator() {
  const container = containerRef.value;
  if (!container) return;
  const button = Array.from(container.querySelectorAll<HTMLElement>("button[data-value]")).find(
    (el) => el.dataset.value === props.modelValue,
  );
  if (!button) return;
  const containerRect = container.getBoundingClientRect();
  const buttonRect = button.getBoundingClientRect();
  Object.assign(indicator, {
    x: buttonRect.left - containerRect.left - container.clientLeft + container.scrollLeft,
    y: buttonRect.top - containerRect.top - container.clientTop + container.scrollTop,
    w: buttonRect.width,
    h: buttonRect.height,
    ready: true,
  });
}

function scheduleUpdate() {
  nextTick(() => requestAnimationFrame(updateIndicator));
}

watch(
  () => props.modelValue,
  () => scheduleUpdate(),
);

watch(
  () => props.options,
  () => scheduleUpdate(),
  { deep: true },
);

function handleResize() {
  updateIndicator();
}

onMounted(() => {
  scheduleUpdate();
  window.addEventListener("resize", handleResize);
  if (containerRef.value && typeof ResizeObserver !== "undefined") {
    resizeObserver = new ResizeObserver(() => updateIndicator());
    resizeObserver.observe(containerRef.value);
  }
});

onBeforeUnmount(() => {
  window.removeEventListener("resize", handleResize);
  resizeObserver?.disconnect();
});
</script>

<template>
  <div
    ref="containerRef"
    class="st-seg st-seg--control"
    :class="{ 'st-seg--ready': indicator.ready }"
    role="tablist"
    :aria-label="ariaLabel"
  >
    <span
      class="st-seg__indicator"
      :style="{
        opacity: indicator.ready ? 1 : 0,
        transform: `translate(${indicator.x}px, ${indicator.y}px)`,
        width: `${indicator.w}px`,
        height: `${indicator.h}px`,
      }"
    />
    <button
      v-for="opt in options"
      :key="opt.value"
      type="button"
      role="tab"
      class="st-seg__item"
      :data-value="opt.value"
      :aria-selected="modelValue === opt.value"
      :class="{ 'st-seg__item--active': modelValue === opt.value }"
      @click="emit('update:modelValue', opt.value)"
    >
      {{ opt.label }}
      <span v-if="opt.count !== undefined" class="st-seg__count">{{ opt.count }}</span>
    </button>
  </div>
</template>
